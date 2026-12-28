//! Conferência, finalização e aprovação da revisão de orçamento (issue 21; decisão 0019).
//!
//! - ORC08: em conferência (edita), finalizada (conferência concluída, não edita) e
//!   aprovada (depois de finalizada);
//! - ORC09: aprovar exige conferência e cálculo atuais; só a revisão sem contrato
//!   vinculado é desaprovada;
//! - ORC20: a conferência lista o que impede finalizar, o que impede aprovar e os avisos,
//!   cada item com o lugar onde se corrige;
//! - ORC25 (issue 14): a exigência técnica da aprovação (ART ou RRT) pode estar pendente
//!   ao finalizar e impede aprovar.
//!
//! O domínio não conhece banco nem endereços: recebe os fatos já carregados e devolve a
//! lista. O banco repete o que é conferível lá.
use crate::budget::{Closure, RevisionState};
use serde::{Deserialize, Serialize};

/// Ato sobre a revisão.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewAction {
    Finalize,
    Return,
    Approve,
    Unapprove,
}

impl ReviewAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Finalize => "finalize",
            Self::Return => "return",
            Self::Approve => "approve",
            Self::Unapprove => "unapprove",
        }
    }
}

/// Seções do resumo da conferência, na ordem do resumo geral.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Section {
    Revision,
    Responsible,
    Sheet,
    Schedule,
    Technical,
    Rule,
    Conference,
}

impl Section {
    pub const ALL: [Self; 7] = [
        Self::Revision,
        Self::Responsible,
        Self::Sheet,
        Self::Schedule,
        Self::Technical,
        Self::Rule,
        Self::Conference,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Revision => "revisao",
            Self::Responsible => "responsavel",
            Self::Sheet => "servicos",
            Self::Schedule => "cronograma",
            Self::Technical => "tecnico",
            Self::Rule => "regra",
            Self::Conference => "conferencia",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Revision => "cabeçalho e versão da revisão",
            Self::Responsible => "responsável técnico",
            Self::Sheet => "serviços, quantidades e preços",
            Self::Schedule => "cronograma",
            Self::Technical => "responsabilidade técnica (ART, RRT e outras exigências)",
            Self::Rule => "regra de aprovação",
            Self::Conference => "resultado da conferência",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewError {
    NotInReview,
    NotFinalized,
    NotApproved,
    ContractLinked,
    Reason,
    /// Outra revisão da variação está em preparação (número dela).
    OtherPreparing(i32),
    /// Uma revisão mais recente da variação já está aprovada (número dela).
    NewerApproved(i32),
}

impl std::fmt::Display for ReviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OtherPreparing(n) => {
                return write!(
                    f,
                    "A revisão {n} desta variação está em conferência ou finalizada. Só a revisão aprovada mais recente da variação, sem outra em preparação, pode ser desaprovada. Para mudar o orçamento, ajuste a revisão {n}."
                );
            }
            Self::NewerApproved(n) => {
                return write!(
                    f,
                    "A revisão {n} desta variação é mais recente e já está aprovada. Só a revisão aprovada mais recente da variação pode ser desaprovada."
                );
            }
            _ => {}
        }
        f.write_str(match self {
            Self::NotInReview => {
                "Só a revisão em conferência é finalizada. Esta revisão já foi finalizada ou aprovada."
            }
            Self::NotFinalized => {
                "Só a revisão finalizada é aprovada ou devolvida. Conclua a conferência e finalize antes."
            }
            Self::NotApproved => "Só a revisão aprovada pode ser desaprovada.",
            Self::ContractLinked => {
                "Esta revisão está vinculada a contrato e não pode ser desaprovada. Para mudar escopo ou preço, crie uma nova revisão desta variação."
            }
            Self::Reason => {
                "Explique o motivo em 10 a 500 caracteres, com ao menos duas palavras de quatro letras ou mais. O motivo fica no histórico."
            }
            Self::OtherPreparing(_) | Self::NewerApproved(_) => "",
        })
    }
}

impl std::error::Error for ReviewError {}

/// Transições permitidas (ORC08, ORC09). A revisão vinculada a contrato não volta.
pub fn transition(
    state: RevisionState,
    contract_linked: bool,
    action: ReviewAction,
) -> Result<RevisionState, ReviewError> {
    use RevisionState as S;
    match (action, state) {
        (ReviewAction::Finalize, S::InReview) if !contract_linked => Ok(S::Finalized),
        (ReviewAction::Finalize, _) => Err(ReviewError::NotInReview),
        (ReviewAction::Return, S::Finalized) if !contract_linked => Ok(S::InReview),
        (ReviewAction::Approve, S::Finalized) if !contract_linked => Ok(S::Approved),
        (ReviewAction::Return | ReviewAction::Approve, _) => Err(ReviewError::NotFinalized),
        (ReviewAction::Unapprove, S::Approved) if contract_linked => {
            Err(ReviewError::ContractLinked)
        }
        (ReviewAction::Unapprove, S::Approved) => Ok(S::InReview),
        (ReviewAction::Unapprove, _) => Err(ReviewError::NotApproved),
    }
}

/// Só a revisão aprovada mais recente da variação, sem outra em preparação, é
/// desaprovada (decisão 0019, A15). `others` traz número, situação e vínculo com contrato
/// das demais revisões da variação.
pub fn unapprove_allowed(
    sequence: i32,
    others: &[(i32, RevisionState, bool)],
) -> Result<(), ReviewError> {
    if let Some((n, _, _)) = others.iter().find(|(_, s, linked)| {
        !linked && matches!(s, RevisionState::InReview | RevisionState::Finalized)
    }) {
        return Err(ReviewError::OtherPreparing(*n));
    }
    if let Some((n, _, _)) = others
        .iter()
        .filter(|(n, s, _)| *s == RevisionState::Approved && *n > sequence)
        .max_by_key(|(n, _, _)| *n)
    {
        return Err(ReviewError::NewerApproved(*n));
    }
    Ok(())
}

pub const REASON_MIN: usize = 10;
pub const REASON_MAX: usize = 500;

/// Motivo de devolução ou desaprovação: 10 a 500 caracteres depois de aparar, sem
/// caracteres de controle, com ao menos duas palavras de quatro letras ou mais (a
/// mensagem de recusa diz exatamente isso).
pub fn reason(value: &str) -> Result<String, ReviewError> {
    let value = value.trim();
    let count = value.chars().count();
    if !(REASON_MIN..=REASON_MAX).contains(&count) || value.chars().any(char::is_control) {
        return Err(ReviewError::Reason);
    }
    let words = value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 3)
        .count();
    if words < 2 {
        return Err(ReviewError::Reason);
    }
    Ok(value.to_owned())
}

/// Peso do achado: impede finalizar (e, portanto, aprovar), impede só aprovar, ou aviso.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Finalize,
    Approve,
    Notice,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Finalize => "finalize",
            Self::Approve => "approve",
            Self::Notice => "notice",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Finalize => "Impede finalizar",
            Self::Approve => "Impede aprovar",
            Self::Notice => "Aviso",
        }
    }
}

/// Onde se corrige.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    Header,
    Managers,
    Sheet,
    Item(String),
    Group(String),
    Schedule,
    Technical,
    Revision(i32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    pub code: &'static str,
    pub level: Level,
    pub target: Target,
    pub message: String,
}

/// Teto de achados do mesmo código com alvo próprio; os demais viram um resumo contado.
pub const FINDINGS_PER_CODE: usize = 50;

#[derive(Clone, Debug, Default)]
pub struct ItemFacts {
    pub id: String,
    pub number: String,
    pub code: String,
    pub quantity_zero: bool,
    pub price_zero: bool,
}

#[derive(Clone, Debug)]
pub struct GroupFacts {
    pub id: String,
    pub number: String,
    pub title: String,
    pub has_items: bool,
    /// Fechamento do cronograma do grupo; ausente sem cronograma.
    pub closure: Option<Closure>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Responsible {
    Missing,
    Inactive,
    Active,
}

/// Exigência técnica avaliada (issue 14).
#[derive(Clone, Debug)]
pub struct TechnicalFacts {
    pub label: String,
    /// Exigida para finalizar; as da aprovação aparecem como "impede aprovar".
    pub at_finalize: bool,
    pub pending: bool,
    pub missing: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ConferenceFacts {
    pub items: Vec<ItemFacts>,
    pub groups: Vec<GroupFacts>,
    pub schedule: bool,
    pub reconciled: bool,
    pub responsible: Responsible,
    pub managers: usize,
    pub technical: Vec<TechnicalFacts>,
    /// Outras revisões aprovadas da mesma variação.
    pub other_approved: Vec<i32>,
    /// Seções que mudaram depois da finalização (cabeçalho, responsável, planilha ou
    /// cronograma): a aprovação exige nova conferência (ORC08).
    pub changed_since_finalize: Vec<Section>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Conference {
    pub findings: Vec<Finding>,
    /// Quantos achados de cada peso existem, inclusive os resumidos.
    pub finalize_blockers: usize,
    pub approve_blockers: usize,
    pub notices: usize,
}

impl Conference {
    pub fn can_finalize(&self) -> bool {
        self.finalize_blockers == 0
    }
    pub fn can_approve(&self) -> bool {
        self.finalize_blockers == 0 && self.approve_blockers == 0
    }
}

struct Builder {
    out: Vec<Finding>,
    counts: [usize; 3],
}

impl Builder {
    fn push(&mut self, code: &'static str, level: Level, target: Target, message: String) {
        self.counts[level as usize] += 1;
        self.out.push(Finding {
            code,
            level,
            target,
            message,
        });
    }
    /// Um achado por linha até o teto; o restante em um resumo com a contagem.
    fn per_item(
        &mut self,
        code: &'static str,
        level: Level,
        hits: Vec<&ItemFacts>,
        each: impl Fn(&ItemFacts) -> String,
        rest: impl Fn(usize) -> String,
    ) {
        let total = hits.len();
        for item in hits.iter().take(FINDINGS_PER_CODE) {
            self.push(code, level, Target::Item(item.id.clone()), each(item));
        }
        if total > FINDINGS_PER_CODE {
            let more = total - FINDINGS_PER_CODE;
            self.counts[level as usize] += more;
            self.out.push(Finding {
                code,
                level,
                target: Target::Sheet,
                message: rest(more),
            });
        }
    }
}

/// Lista de conferência (ORC20) em ordem estável: impede finalizar, impede aprovar e
/// avisos; dentro de cada peso, na ordem da verificação e da planilha.
pub fn conference(facts: &ConferenceFacts) -> Conference {
    let mut b = Builder {
        out: vec![],
        counts: [0; 3],
    };
    match facts.responsible {
        Responsible::Missing => b.push(
            "responsible_missing",
            Level::Finalize,
            Target::Header,
            "Defina o responsável técnico pelo orçamento no cabeçalho.".into(),
        ),
        Responsible::Inactive => b.push(
            "responsible_inactive",
            Level::Finalize,
            Target::Header,
            "O responsável técnico indicado está inativo no cadastro. Indique um profissional ativo no cabeçalho.".into(),
        ),
        Responsible::Active => {}
    }
    if facts.managers == 0 {
        b.push(
            "manager_missing",
            Level::Finalize,
            Target::Managers,
            "O orçamento não tem gestor ativo. Peça ao administrador para indicar um gestor."
                .into(),
        );
    }
    if facts.items.is_empty() {
        b.push(
            "no_items",
            Level::Finalize,
            Target::Sheet,
            "A revisão não tem serviços. Inclua os serviços na planilha antes de conferir.".into(),
        );
    }
    b.per_item(
        "item_quantity_zero",
        Level::Finalize,
        facts.items.iter().filter(|i| i.quantity_zero).collect(),
        |i| {
            format!(
                "Serviço {} ({}) com quantidade zero. Informe a quantidade ou exclua o serviço.",
                i.number, i.code
            )
        },
        |n| {
            format!(
                "Mais {n} serviços com quantidade zero. Use a busca da planilha para encontrá-los."
            )
        },
    );
    if !facts.reconciled {
        b.push(
            "totals_not_reconciled",
            Level::Finalize,
            Target::Sheet,
            "A soma dos grupos não confere com o total da revisão. Atualize a planilha e avise o suporte se continuar.".into(),
        );
    }
    if !facts.schedule {
        b.push(
            "schedule_missing",
            Level::Finalize,
            Target::Schedule,
            "Defina início e prazo do cronograma orçamentário.".into(),
        );
    }
    for g in facts.groups.iter().filter(|g| g.has_items) {
        match &g.closure {
            Some(Closure::Closed) | None => {}
            Some(other) => b.push(
                "schedule_group_open",
                Level::Finalize,
                Target::Group(g.id.clone()),
                format!(
                    "Cronograma do grupo {} {}: {}. Ajuste os percentuais para fechar 100%.",
                    g.number,
                    g.title,
                    other.text()
                ),
            ),
        }
    }
    for t in facts
        .technical
        .iter()
        .filter(|t| t.pending && t.at_finalize)
    {
        b.push(
            "technical_finalize",
            Level::Finalize,
            Target::Technical,
            technical_text(t),
        );
    }
    for t in facts
        .technical
        .iter()
        .filter(|t| t.pending && !t.at_finalize)
    {
        b.push(
            "technical_approve",
            Level::Approve,
            Target::Technical,
            technical_text(t),
        );
    }
    if !facts.changed_since_finalize.is_empty() {
        let names: Vec<&str> = facts
            .changed_since_finalize
            .iter()
            .map(|s| s.label())
            .collect();
        b.push(
            "changed_since_finalize",
            Level::Approve,
            Target::Header,
            format!(
                "Mudou depois da finalização: {}. Devolva a revisão para conferência e finalize de novo antes de aprovar.",
                names.join("; ")
            ),
        );
    }
    b.per_item(
        "item_price_zero",
        Level::Notice,
        facts.items.iter().filter(|i| i.price_zero).collect(),
        |i| {
            format!(
                "Serviço {} ({}) com preço unitário zero. Confira se é um serviço sem custo.",
                i.number, i.code
            )
        },
        |n| format!("Mais {n} serviços com preço unitário zero."),
    );
    for g in facts.groups.iter().filter(|g| !g.has_items) {
        b.push(
            "group_empty",
            Level::Notice,
            Target::Group(g.id.clone()),
            format!("O grupo {} {} não tem serviços.", g.number, g.title),
        );
    }
    for s in &facts.other_approved {
        b.push(
            "other_approved",
            Level::Notice,
            Target::Revision(*s),
            format!(
                "A revisão {s} desta variação já está aprovada e continua valendo. Se esta também for aprovada, o contrato escolhe qual das duas vale."
            ),
        );
    }
    let mut findings = b.out;
    findings.sort_by_key(|f| f.level);
    Conference {
        findings,
        finalize_blockers: b.counts[Level::Finalize as usize],
        approve_blockers: b.counts[Level::Approve as usize],
        notices: b.counts[Level::Notice as usize],
    }
}

fn technical_text(t: &TechnicalFacts) -> String {
    if t.missing.is_empty() {
        format!("{}: pendente.", t.label)
    } else {
        format!("{}: {}", t.label, t.missing.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decimal::ExactDecimal;
    use std::str::FromStr;

    fn item(n: &str, q0: bool, p0: bool) -> ItemFacts {
        ItemFacts {
            id: format!("i{n}"),
            number: n.into(),
            code: format!("SRV-{n}"),
            quantity_zero: q0,
            price_zero: p0,
        }
    }

    fn group(n: &str, has_items: bool, closure: Closure) -> GroupFacts {
        GroupFacts {
            id: format!("g{n}"),
            number: n.into(),
            title: format!("Grupo fictício {n}"),
            has_items,
            closure: Some(closure),
        }
    }

    fn clean() -> ConferenceFacts {
        ConferenceFacts {
            items: vec![item("1.1", false, false), item("2.1", false, false)],
            groups: vec![
                group("1", true, Closure::Closed),
                group("2", true, Closure::Closed),
            ],
            schedule: true,
            reconciled: true,
            responsible: Responsible::Active,
            managers: 1,
            technical: vec![],
            other_approved: vec![],
            changed_since_finalize: vec![],
        }
    }

    fn codes(c: &Conference) -> Vec<&'static str> {
        c.findings.iter().map(|f| f.code).collect()
    }

    #[test]
    fn clean_revision_finalizes_and_approves() {
        let c = conference(&clean());
        assert!(c.findings.is_empty());
        assert!(c.can_finalize() && c.can_approve());
    }

    #[test]
    fn schedule_structure_and_responsible_block_finalization() {
        // Critério 1: sem cronograma válido, estrutura consistente ou responsável.
        let point = ExactDecimal::from_str("0.01").unwrap();
        let mut f = clean();
        f.groups[0].closure = Some(Closure::Missing(point));
        f.groups[1].closure = Some(Closure::Exceeds(point));
        let c = conference(&f);
        assert_eq!(c.finalize_blockers, 2);
        assert!(
            c.findings[0].message.contains("Faltam 0,01 pontos"),
            "{:?}",
            c.findings
        );
        assert!(c.findings[1].message.contains("Passa 0,01 pontos"));
        assert_eq!(c.findings[0].target, Target::Group("g1".into()));
        assert!(!c.can_finalize());

        let mut f = clean();
        f.schedule = false;
        for g in &mut f.groups {
            g.closure = None;
        }
        let c = conference(&f);
        assert_eq!(codes(&c), ["schedule_missing"]);
        assert!(!c.can_finalize());

        let mut f = clean();
        f.reconciled = false;
        assert_eq!(codes(&conference(&f)), ["totals_not_reconciled"]);

        for (who, code) in [
            (Responsible::Missing, "responsible_missing"),
            (Responsible::Inactive, "responsible_inactive"),
        ] {
            let mut f = clean();
            f.responsible = who;
            let c = conference(&f);
            assert_eq!(codes(&c), [code]);
            assert!(!c.can_finalize());
        }
        let mut f = clean();
        f.managers = 0;
        assert_eq!(codes(&conference(&f)), ["manager_missing"]);
        let mut f = clean();
        f.items.clear();
        assert!(codes(&conference(&f)).contains(&"no_items"));
    }

    #[test]
    fn quantity_zero_blocks_and_points_to_the_line_while_price_zero_only_warns() {
        // ORC20: serviço sem quantidade impede; o alvo é a linha. Preço zero é aviso: o
        // orçamento não marca serviço gratuito (decisão 0019, D3).
        let mut f = clean();
        f.items[1].quantity_zero = true;
        f.items[0].price_zero = true;
        let c = conference(&f);
        assert_eq!(c.findings[0].target, Target::Item("i2.1".into()));
        assert_eq!(c.findings[0].level, Level::Finalize);
        assert!(c.findings[0].message.contains("2.1"));
        assert_eq!(c.findings[1].level, Level::Notice);
        assert_eq!((c.finalize_blockers, c.notices), (1, 1));
        assert!(!c.can_finalize());
    }

    #[test]
    fn many_findings_are_capped_with_a_counted_summary() {
        let mut f = clean();
        f.items = (0..20_000)
            .map(|n| item(&n.to_string(), true, false))
            .collect();
        let c = conference(&f);
        assert_eq!(c.findings.len(), FINDINGS_PER_CODE + 1);
        assert_eq!(c.finalize_blockers, 20_000);
        assert!(c.findings.last().unwrap().message.contains("Mais 19950"));
    }

    #[test]
    fn technical_approval_requirement_warns_at_finalization_and_blocks_approval() {
        // Critério 5 e ORC25.
        let mut f = clean();
        f.technical = vec![TechnicalFacts {
            label: "ART ou RRT de orçamento".into(),
            at_finalize: false,
            pending: true,
            missing: vec!["Falta o registro.".into()],
        }];
        let c = conference(&f);
        assert!(c.can_finalize());
        assert!(!c.can_approve());
        assert_eq!(c.findings[0].level, Level::Approve);
        f.technical[0].at_finalize = true;
        assert!(!conference(&f).can_finalize());
        f.technical[0].pending = false;
        assert!(conference(&f).can_approve());
    }

    #[test]
    fn change_after_finalization_blocks_approval_only() {
        let mut f = clean();
        f.changed_since_finalize = vec![Section::Responsible];
        let c = conference(&f);
        assert!(c.can_finalize() && !c.can_approve());
        assert!(c.findings[0].message.contains("responsável técnico"));
    }

    #[test]
    fn notices_do_not_block() {
        let mut f = clean();
        f.groups.push(group("3", false, Closure::Empty));
        f.other_approved = vec![1];
        let c = conference(&f);
        assert_eq!(c.notices, 2);
        assert!(c.can_approve());
    }

    #[test]
    fn transitions_follow_the_state_table_and_linked_revision_does_not_return() {
        use ReviewAction as A;
        use RevisionState as S;
        let mut allowed = vec![];
        for state in S::ALL {
            for linked in [false, true] {
                for action in [A::Finalize, A::Return, A::Approve, A::Unapprove] {
                    if let Ok(to) = transition(*state, linked, action) {
                        allowed.push((*state, linked, action, to));
                    }
                }
            }
        }
        assert_eq!(
            allowed,
            vec![
                (S::InReview, false, A::Finalize, S::Finalized),
                (S::Finalized, false, A::Return, S::InReview),
                (S::Finalized, false, A::Approve, S::Approved),
                (S::Approved, false, A::Unapprove, S::InReview),
            ]
        );
        assert_eq!(
            transition(S::Approved, true, A::Unapprove),
            Err(ReviewError::ContractLinked)
        );
    }

    #[test]
    fn reasons_are_bounded_and_have_words() {
        let long = "palavra ".repeat(70);
        for bad in [
            "",
            "ok",
            "ajuste ok",
            "123456789",
            "aaaaaaaaaa",
            long.as_str(),
            "linha um\u{7}linha dois",
        ] {
            assert_eq!(reason(bad), Err(ReviewError::Reason), "{bad:?}");
        }
        assert_eq!(
            reason("  Corrigir quantidade da escavação  ").unwrap(),
            "Corrigir quantidade da escavação"
        );
    }

    #[test]
    fn only_the_latest_approved_revision_without_another_in_preparation_is_unapproved() {
        use RevisionState as S;
        assert_eq!(unapprove_allowed(1, &[]), Ok(()));
        assert_eq!(
            unapprove_allowed(1, &[(2, S::InReview, false)]),
            Err(ReviewError::OtherPreparing(2))
        );
        assert_eq!(
            unapprove_allowed(1, &[(2, S::Finalized, false)]),
            Err(ReviewError::OtherPreparing(2))
        );
        assert_eq!(
            unapprove_allowed(1, &[(2, S::Approved, false), (3, S::Approved, true)]),
            Err(ReviewError::NewerApproved(3))
        );
        assert_eq!(unapprove_allowed(3, &[(1, S::Approved, false)]), Ok(()));
        let text = ReviewError::OtherPreparing(2).to_string();
        assert!(
            text.contains("revisão 2") && text.contains("ajuste"),
            "{text}"
        );
        assert!(ReviewError::Reason.to_string().contains("quatro letras"));
    }
}
