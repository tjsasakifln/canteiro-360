//! Caixa de pendências (issue 15): categorias, prioridade, prazos, lembretes e
//! transições de um item. Tudo aqui é decisão do produto (docs/decisoes/0013); nenhuma
//! regra vem do SICOP. Não há dinheiro nem quantidade: só datas civis.
use crate::CivilDate;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Approval,
    Deadline,
    Task,
    Notice,
}

impl Category {
    pub const ALL: [Category; 4] = [
        Category::Approval,
        Category::Deadline,
        Category::Task,
        Category::Notice,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Approval => "approval",
            Category::Deadline => "deadline",
            Category::Task => "task",
            Category::Notice => "notice",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    pub fn label(self) -> &'static str {
        match self {
            Category::Approval => "Aprovações",
            Category::Deadline => "Prazos",
            Category::Task => "Tarefas",
            Category::Notice => "Avisos",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Impact {
    Blocking,
    High,
    Normal,
    Low,
}

impl Impact {
    pub const ALL: [Impact; 4] = [Impact::Blocking, Impact::High, Impact::Normal, Impact::Low];
    pub fn as_str(self) -> &'static str {
        match self {
            Impact::Blocking => "blocking",
            Impact::High => "high",
            Impact::Normal => "normal",
            Impact::Low => "low",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    pub fn label(self) -> &'static str {
        match self {
            Impact::Blocking => "Bloqueia uma etapa",
            Impact::High => "Impacto alto",
            Impact::Normal => "Impacto normal",
            Impact::Low => "Informativo",
        }
    }
}

/// Essencial: aprovação aguardando decisão, item que bloqueia uma etapa ou prazo de
/// impacto alto. Essencial não é silenciado e sempre é comunicado.
pub fn is_essential(category: Category, impact: Impact) -> bool {
    matches!(category, Category::Approval)
        || matches!(impact, Impact::Blocking)
        || (matches!(category, Category::Deadline) && matches!(impact, Impact::High))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemStatus {
    Open,
    Resolved,
    Withdrawn,
    Forwarded,
    Dismissed,
}

impl ItemStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemStatus::Open => "open",
            ItemStatus::Resolved => "resolved",
            ItemStatus::Withdrawn => "withdrawn",
            ItemStatus::Forwarded => "forwarded",
            ItemStatus::Dismissed => "dismissed",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [
            ItemStatus::Open,
            ItemStatus::Resolved,
            ItemStatus::Withdrawn,
            ItemStatus::Forwarded,
            ItemStatus::Dismissed,
        ]
        .into_iter()
        .find(|s| s.as_str() == value)
    }
}

/// Distância do prazo, em dias civis, no dia de hoje.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    Overdue { days: u32 },
    DueToday,
    DueSoon { days: u32 },
    Later { days: u32 },
    NoDeadline,
}

fn signed_days(from: CivilDate, to: CivilDate) -> i64 {
    to.as_naive_date()
        .signed_duration_since(from.as_naive_date())
        .num_days()
}

pub fn urgency(due: Option<CivilDate>, today: CivilDate) -> Urgency {
    let Some(due) = due else {
        return Urgency::NoDeadline;
    };
    let days = signed_days(today, due);
    let n = u32::try_from(days.unsigned_abs()).unwrap_or(u32::MAX);
    match days {
        d if d < 0 => Urgency::Overdue { days: n },
        0 => Urgency::DueToday,
        1..=7 => Urgency::DueSoon { days: n },
        _ => Urgency::Later { days: n },
    }
}

impl Urgency {
    /// Grupo da lista, na ordem em que aparece.
    pub fn group(self) -> (u8, &'static str) {
        match self {
            Urgency::Overdue { .. } => (0, "Vencidas"),
            Urgency::DueToday => (1, "Vencem hoje"),
            Urgency::DueSoon { .. } => (2, "Próximos 7 dias"),
            Urgency::Later { .. } | Urgency::NoDeadline => (3, "Sem prazo próximo"),
        }
    }

    /// Texto do prazo, com a data em DD/MM/AAAA.
    pub fn text(self, due: Option<CivilDate>) -> String {
        let date = due
            .map(|d| d.as_naive_date().format("%d/%m/%Y").to_string())
            .unwrap_or_default();
        match self {
            Urgency::Overdue { days: 1 } => format!("Vencida há 1 dia, em {date}"),
            Urgency::Overdue { days } => format!("Vencida há {days} dias, em {date}"),
            Urgency::DueToday => format!("Vence hoje, {date}"),
            Urgency::DueSoon { days: 1 } => format!("Vence amanhã, {date}"),
            Urgency::DueSoon { days } | Urgency::Later { days } => {
                format!("Vence em {days} dias, em {date}")
            }
            Urgency::NoDeadline => "Sem prazo definido".into(),
        }
    }
}

/// Fatos de um item para ordenar a lista.
#[derive(Clone, Copy, Debug)]
pub struct PriorityFacts {
    pub category: Category,
    pub impact: Impact,
    pub due: Option<CivilDate>,
    /// Instante de criação em segundos, para desempate estável.
    pub created: i64,
}

/// Chave de ordenação: vencidas, hoje, essenciais nos próximos 7 dias, essenciais sem
/// prazo, demais nos próximos 7 dias, prazo distante, sem prazo; depois o impacto, o prazo
/// e a criação. Revisão 015, M-5: um essencial sem prazo (aprovação que bloqueia) não fica
/// abaixo de um acompanhamento informativo só porque este tem data.
pub fn priority_key(item: &PriorityFacts, today: CivilDate) -> (u8, u8, Option<CivilDate>, i64) {
    let bucket = bucket(item, today);
    let impact = match item.impact {
        Impact::Blocking => 0,
        Impact::High => 1,
        Impact::Normal => 2,
        Impact::Low => 3,
    };
    (bucket, impact, item.due, item.created)
}

fn bucket(item: &PriorityFacts, today: CivilDate) -> u8 {
    let essential = is_essential(item.category, item.impact);
    match urgency(item.due, today) {
        Urgency::Overdue { .. } => 0,
        Urgency::DueToday => 1,
        Urgency::DueSoon { .. } if essential => 2,
        Urgency::NoDeadline if essential => 3,
        Urgency::DueSoon { .. } => 4,
        Urgency::Later { .. } => 5,
        Urgency::NoDeadline => 6,
    }
}

/// Grupo da lista em que o item aparece, na ordem da chave de prioridade.
pub fn group_title(item: &PriorityFacts, today: CivilDate) -> &'static str {
    match bucket(item, today) {
        0 => "Vencidas",
        1 => "Vencem hoje",
        2 => "Próximos 7 dias",
        3 => "Essenciais sem prazo",
        4 => "Próximos 7 dias, não essenciais",
        _ => "Sem prazo próximo",
    }
}

/// Etapas de comunicação de um item com prazo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Created,
    Due7,
    Due1,
    Due0,
    Overdue(u8),
}

/// Dias depois do vencimento em que há lembrete; depois disso, só na caixa.
pub const OVERDUE_STAGES: [u8; 4] = [1, 7, 14, 21];

impl Stage {
    pub fn as_str(self) -> String {
        match self {
            Stage::Created => "created".into(),
            Stage::Due7 => "due_7".into(),
            Stage::Due1 => "due_1".into(),
            Stage::Due0 => "due_0".into(),
            Stage::Overdue(d) => format!("overdue_{d}"),
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "created" => Some(Stage::Created),
            "due_7" => Some(Stage::Due7),
            "due_1" => Some(Stage::Due1),
            "due_0" => Some(Stage::Due0),
            other => other
                .strip_prefix("overdue_")
                .and_then(|d| d.parse::<u8>().ok())
                .filter(|d| OVERDUE_STAGES.contains(d))
                .map(Stage::Overdue),
        }
    }
}

/// Próximo lembrete: no máximo um, o da etapa atual, se ainda não foi enviado e se
/// nada foi comunicado hoje. Trabalho parado não gera a fila de etapas perdidas.
pub fn next_stage(
    due: Option<CivilDate>,
    today: CivilDate,
    sent: &[Stage],
    sent_today: bool,
) -> Option<Stage> {
    if sent_today {
        return None;
    }
    let due = due?;
    let days = signed_days(today, due);
    let current = match days {
        d if d > 7 => return None,
        2..=7 => Stage::Due7,
        1 => Stage::Due1,
        0 => Stage::Due0,
        d => {
            let late = d.unsigned_abs();
            let stage = OVERDUE_STAGES
                .iter()
                .rev()
                .find(|s| u64::from(**s) <= late)
                .copied()?;
            Stage::Overdue(stage)
        }
    };
    (!sent.contains(&current)).then_some(current)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxAct {
    Forward,
    Mute,
    Unmute,
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxError {
    NotOpen,
    EssentialCannotBeMuted,
    OnlyNoticesCanBeDismissed,
    NoticesAreNotForwarded,
    ForwardToSelf,
}

impl fmt::Display for InboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            InboxError::NotOpen => "Este item já foi concluído, encaminhado ou retirado. Atualize a lista para ver a situação atual.",
            InboxError::EssentialCannotBeMuted => "Este aviso é essencial porque bloqueia uma decisão ou um prazo. Você pode encaminhá-lo, mas não silenciá-lo.",
            InboxError::OnlyNoticesCanBeDismissed => "Somente avisos informativos podem ser marcados como lidos. Para concluir este item, resolva-o na tela indicada.",
            InboxError::NoticesAreNotForwarded => "Avisos informativos não são encaminhados. Marque como lido quando não precisar mais dele.",
            InboxError::ForwardToSelf => "Escolha outra pessoa para encaminhar o item.",
        })
    }
}

impl std::error::Error for InboxError {}

/// Transição de um item pela própria pessoa. Resolver e retirar são do produtor.
pub fn transition(
    status: ItemStatus,
    category: Category,
    impact: Impact,
    act: InboxAct,
) -> Result<ItemStatus, InboxError> {
    if status != ItemStatus::Open {
        return Err(InboxError::NotOpen);
    }
    match act {
        InboxAct::Mute if is_essential(category, impact) => Err(InboxError::EssentialCannotBeMuted),
        InboxAct::Mute | InboxAct::Unmute => Ok(ItemStatus::Open),
        InboxAct::Dismiss if category != Category::Notice => {
            Err(InboxError::OnlyNoticesCanBeDismissed)
        }
        InboxAct::Dismiss => Ok(ItemStatus::Dismissed),
        InboxAct::Forward if category == Category::Notice => {
            Err(InboxError::NoticesAreNotForwarded)
        }
        InboxAct::Forward => Ok(ItemStatus::Forwarded),
    }
}

/// Se o item deve ser comunicado: essencial sempre; não essencial conforme a preferência
/// da categoria e se o item não foi silenciado.
pub fn should_communicate(essential: bool, quiet_category: bool, muted: bool) -> bool {
    essential || !(quiet_category || muted)
}
