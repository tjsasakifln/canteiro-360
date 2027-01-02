//! OP14, OP20 e REL01 a REL04. Busca por palavra familiar, filtros e relatórios.
use crate::{
    CivilDate, EntityId,
    decimal::{AllocationWeight, DecimalError, Money, allocate_money},
    finance::sub,
    maintenance::keyed,
    portfolio::LocalityAllocation,
};
use serde::{Deserialize, Serialize};

/// Muda quando a regra de origem ou de soma de um relatório muda.
pub const REPORT_VERSION: u32 = 1;
pub const REPORT_ROWS: usize = 20_000;

keyed!(ReportKind {
    Consistency => "consistency", "Pendências e consistência";
    Portfolio => "portfolio", "Carteira por obra";
    Municipality => "municipality", "Carteira por município";
    Contracts => "contracts", "Ficha dos contratos";
    Services => "services", "Serviços contratados";
    Budgets => "budgets", "Orçamentos";
    Schedules => "schedules", "Cronogramas contratuais";
    Measurements => "measurements", "Medições definitivas";
    Receivables => "receivables", "Recebimentos";
    Payables => "payables", "Pagamentos";
    PreAmendments => "pre_amendments", "Pré-aditivos";
    Amendments => "amendments", "Aditivos";
    Pauses => "pauses", "Paralisações";
    Diary => "diary", "Diário de obra";
    Quality => "quality", "Advertências e não conformidades";
    Receptions => "receptions", "Conclusão e recebimento";
    Maintenance => "maintenance", "Manutenção";
    Documents => "documents", "Documentos";
    History => "history", "Histórico";
});

keyed!(Consistency {
    Inconsistent => "inconsistent", "Inconsistência";
    Missing => "missing", "Falta obrigatória";
    Optional => "optional", "Ausência opcional";
    Correct => "correct", "Correto";
});

impl ReportKind {
    /// Relatórios com valores de caixa exigem papel financeiro no registro.
    pub const fn financial(self) -> bool {
        matches!(
            self,
            Self::Portfolio | Self::Municipality | Self::Receivables | Self::Payables
        )
    }
    /// Posição atual, sem data própria para limitar por período.
    pub const fn positional(self) -> bool {
        matches!(
            self,
            Self::Consistency
                | Self::Portfolio
                | Self::Municipality
                | Self::Services
                | Self::Budgets
        )
    }
    pub const fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Consistency => &["Situação", "Registro", "Conferência", "Detalhe"],
            Self::Portfolio => &[
                "Obra",
                "Municípios",
                "Situação",
                "Custo comprometido",
                "Custo medido",
                "Custo pago",
                "Custo final previsto",
                "Receita contratada",
                "Receita medida",
                "Receita recebida",
            ],
            Self::Municipality => &[
                "Município",
                "Obras",
                "Custo comprometido",
                "Custo medido",
                "Custo pago",
                "Receita contratada",
                "Receita medida",
                "Receita recebida",
            ],
            Self::Contracts => &[
                "Contrato",
                "Objeto",
                "Natureza",
                "Início",
                "Término vigente",
                "Valor vigente",
                "Aditivos",
                "Situação",
            ],
            Self::Services => &[
                "Contrato",
                "Obra",
                "Natureza",
                "Código",
                "Serviço",
                "Unidade",
                "Quantidade",
                "Preço unitário",
                "Valor",
            ],
            Self::Budgets => &[
                "Orçamento",
                "Revisão",
                "Situação",
                "Serviços",
                "Valor",
                "Salvo em",
            ],
            Self::Schedules => &[
                "Contrato",
                "Versão",
                "Vigência",
                "Início",
                "Término",
                "Motivo",
            ],
            Self::Measurements => &[
                "Contrato",
                "Obra",
                "Natureza",
                "Medição",
                "Definitiva em",
                "Base",
                "Total com reajuste",
            ],
            Self::Receivables | Self::Payables => &[
                "Registro",
                "Título",
                "Parte",
                "Vencimento",
                "Bruto",
                "Líquido",
                "Baixado",
                "Em aberto",
            ],
            Self::PreAmendments => &["Contrato", "Proposta", "Variação", "Situação", "Registro"],
            Self::Amendments => &[
                "Contrato",
                "Aditivo",
                "Vigência",
                "Valor resultante",
                "Fundamento",
            ],
            Self::Pauses => &["Contrato", "Obra", "Início", "Reinício", "Situação"],
            Self::Diary => &[
                "Obra",
                "Contrato",
                "Data",
                "Revisão",
                "Responsável",
                "Fotos",
            ],
            Self::Quality => &[
                "Obra",
                "Contrato",
                "Tipo",
                "Ocorrência",
                "Data",
                "Prazo",
                "Situação",
            ],
            Self::Receptions => &["Contrato", "Obra", "Ato", "Data", "Registro"],
            Self::Maintenance => &[
                "Ativo",
                "Pedido",
                "Tipo",
                "Prioridade",
                "Situação",
                "Observado em",
                "Ordens",
                "Medido",
            ],
            Self::Documents => &[
                "Registro",
                "Arquivo",
                "Descrição",
                "Categoria",
                "Revisão",
                "Enviado em",
                "SHA-256",
            ],
            Self::History => &["Registro", "Ato", "Quem", "Motivo", "Data"],
        }
    }
    /// Coluna de natureza: receita e custo nunca entram na mesma soma.
    pub const fn nature(self) -> Option<usize> {
        match self {
            Self::Services | Self::Measurements => Some(2),
            _ => None,
        }
    }
    /// Colunas de valor que podem ser somadas.
    pub const fn summed(self) -> &'static [usize] {
        match self {
            Self::Portfolio => &[3, 4, 5, 6, 7, 8, 9],
            Self::Municipality => &[2, 3, 4, 5, 6, 7],
            Self::Services => &[8],
            Self::Measurements => &[5, 6],
            Self::Receivables | Self::Payables => &[4, 5, 6, 7],
            Self::Maintenance => &[6, 7],
            _ => &[],
        }
    }
    /// O que a soma considera, em uma frase para quem lê.
    pub const fn policy(self) -> &'static str {
        match self {
            Self::Consistency => {
                "Compara os registros atuais. Uma ausência opcional não impede o andamento."
            }
            Self::Portfolio => {
                "Cada contrato entra uma vez em cada obra, pela parcela dela. As etapas mostram o mesmo valor em momentos diferentes e não devem ser somadas entre si."
            }
            Self::Municipality => {
                "O valor de cada obra é dividido pelos percentuais do cadastro. A soma dos municípios é igual à da carteira."
            }
            Self::Measurements => {
                "Somente a revisão definitiva vigente de cada medição, já sem supressões aprovadas."
            }
            Self::Receivables | Self::Payables => {
                "Títulos ativos. O valor em aberto é o líquido menos as baixas não estornadas. Com uma obra escolhida, cada título mostra só a parcela dela."
            }
            Self::Services => "Serviços do orçamento vinculado ao contrato, antes dos aditivos.",
            Self::Maintenance => {
                "Pedidos dos ativos em que você atua. Ordens mostra o autorizado e Medido, o que já entrou em medição."
            }
            Self::Diary => "Somente registros confirmados, na revisão mais recente.",
            Self::Documents => "Todas as revisões guardadas dos arquivos que você pode consultar.",
            _ => "Registros que você pode consultar, na situação da data de corte.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ReportError {
    #[error("Confira o período: a data final não pode ser anterior à inicial.")]
    Period,
    #[error("Informe o município com até 120 caracteres.")]
    Municipality,
    #[error("Dê um nome ao filtro, com 2 a 120 caracteres.")]
    Name,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportFilter {
    pub kind: ReportKind,
    pub work: Option<EntityId>,
    /// Município e UF, como em `Joinville/SC`. Vale para a carteira.
    pub municipality: Option<String>,
    pub from: Option<CivilDate>,
    pub to: Option<CivilDate>,
}

impl ReportFilter {
    pub fn new(kind: ReportKind) -> Self {
        Self {
            kind,
            work: None,
            municipality: None,
            from: None,
            to: None,
        }
    }
    pub fn validate(&self) -> Result<(), ReportError> {
        if let (Some(from), Some(to)) = (self.from, self.to)
            && to < from
        {
            return Err(ReportError::Period);
        }
        if self
            .municipality
            .as_deref()
            .is_some_and(|m| m.trim().is_empty() || m.chars().count() > 120)
        {
            return Err(ReportError::Municipality);
        }
        Ok(())
    }
}

/// Minúsculas sem acento, para que "medicao" encontre "Medição".
pub fn folded(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            _ => c,
        })
        .collect()
}

/// Até oito palavras da busca. Vazio não pesquisa nada.
pub fn words(query: &str) -> Vec<String> {
    folded(query)
        .split_whitespace()
        .take(8)
        .map(|w| w.chars().take(60).collect())
        .collect()
}

pub struct Task {
    pub key: &'static str,
    pub label: &'static str,
    pub path: &'static str,
    /// Outras palavras que as pessoas usam para a mesma tarefa.
    pub words: &'static str,
}

macro_rules! tasks {
    ($($key:literal, $label:literal, $path:literal, $words:literal;)+) => {
        pub const TASKS: &[Task] = &[$(Task { key: $key, label: $label, path: $path, words: $words }),+];
    };
}
tasks! {
    "obras", "Obras e mapa da carteira", "/carteira", "obra empreendimento municipio localizacao mapa carteira";
    "cadastros", "Pessoas e empresas", "/cadastros", "fornecedor cliente cnpj cpf cadastro profissional banco";
    "projetos", "Projetos e entregas", "/projetos", "projeto entrega escopo aceite";
    "revisoes", "Revisões de projeto", "/privado/revisoes", "planta desenho revisao rfi duvida disciplina";
    "cronograma-projeto", "Cronograma de projeto", "/privado/cronograma-projeto", "tarefa caminho critico prazo linha de base";
    "riscos", "Riscos, problemas e mudanças", "/privado/riscos", "risco problema mudanca impacto";
    "obrigacoes", "Obrigações técnicas", "/obrigacoes", "art rrt licenca obrigacao vencimento";
    "documentos", "Documentos", "/documentos", "arquivo pdf anexo enviar documento";
    "orcamentos", "Orçamentos", "/orcamentos", "orcamento preco custo composicao bdi planilha";
    "contratacao", "Contratação", "/privado/contratacao", "contrato cotacao proposta fornecedor formalizar";
    "pre-aditivos", "Pré-aditivos", "/privado/pre-aditivos", "pre-aditivo acrescimo supressao alteracao";
    "aditivos", "Aditivos", "/privado/aditivos", "aditivo prorrogacao termo prazo valor";
    "planejamento", "Planejamento da execução", "/privado/planejamento", "cronograma contratual reprogramacao parcela";
    "inicio", "Ordem de início", "/privado/inicio", "ordem de servico inicio comecar";
    "diario", "Diário de obra", "/privado/diario", "diario clima equipe foto rdo";
    "qualidade", "Qualidade e advertências", "/privado/qualidade", "nao conformidade advertencia vistoria defeito";
    "paralisacoes", "Paralisações", "/privado/paralisacoes", "parar suspender reiniciar paralisacao";
    "medicoes", "Medições", "/privado/medicoes", "medir medicao quantidade boletim";
    "conferencia", "Conferência técnica das medições", "/privado/conferencia-medicoes", "conferir comissao validar medicao";
    "correcoes", "Correções de medição", "/privado/correcoes", "corrigir supressao reajuste erro";
    "decisoes", "Decisões", "/privado/decisoes", "aprovar aprovacao autorizar alcada decisao";
    "financeiro", "Financeiro", "/privado/financeiro", "pagar receber titulo nota fiscal baixa caixa retencao";
    "manutencao", "Manutenção", "/privado/manutencao", "pedido chamado conserto manutencao ordem";
    "acordos", "Acordos de manutenção", "/privado/manutencao/acordos", "lote ata catalogo desconto manutencao";
    "entrega", "Entrega e recebimento da obra", "/privado/entrega", "termo provisorio definitivo recebimento conclusao garantia";
    "encerramento", "Encerramento de contrato", "/privado/encerramento", "rescisao encerrar distrato fim";
    "implantacao", "Implantação de obra existente", "/privado/implantacao", "migracao legado historico saldo importar sistema anterior";
    "pendencias", "Pendências e avisos", "/pendencias", "aviso notificacao tarefa pendencia";
    "compartilhar", "Compartilhar com cliente ou fornecedor", "/privado/compartilhar", "enviar convidar portal externo";
    "recebidos", "Itens recebidos", "/privado/portal", "portal recebido aceite proposta";
    "relatorios", "Relatórios", "/privado/relatorios", "relatorio exportar excel pdf total grafico";
    "permissoes", "Permissões", "/permissoes", "acesso papel permissao liberar";
    "empresa", "Empresa e convites", "/organizacoes", "empresa convite membro usuario";
}

pub fn task(key: &str) -> Option<&'static Task> {
    TASKS.iter().find(|t| t.key == key)
}

/// Singular aproximado: "medições" e "medição" são a mesma procura.
fn stem(word: &str) -> String {
    if let Some(base) = word.strip_suffix("oes") {
        format!("{base}ao")
    } else if word.len() > 3 {
        word.strip_suffix('s').unwrap_or(word).to_owned()
    } else {
        word.to_owned()
    }
}

/// Tarefas que contêm todas as palavras, com o nome antes dos sinônimos.
pub fn find_tasks(query: &str) -> Vec<&'static Task> {
    let wanted = words(query).iter().map(|w| stem(w)).collect::<Vec<_>>();
    if wanted.is_empty() {
        return vec![];
    }
    let stems = |text: &str| folded(text).split([' ', ',']).map(stem).collect::<Vec<_>>();
    // Uma palavra casa pelo começo, para "med" não achar "remediar".
    let has = |stems: &[String], w: &String| stems.iter().any(|x| x.starts_with(w.as_str()));
    let mut found = TASKS
        .iter()
        .filter_map(|t| {
            let (label, other) = (stems(t.label), stems(t.words));
            let rank = if label[0].starts_with(wanted[0].as_str()) {
                0
            } else {
                1 + u8::from(!wanted.iter().all(|w| has(&label, w)))
            };
            wanted
                .iter()
                .all(|w| has(&label, w) || has(&other, w))
                .then_some((rank, t))
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|(rank, t)| (*rank, t.label));
    found.into_iter().map(|(_, t)| t).collect()
}

/// Divide o valor da obra pelos municípios, sem perder nem criar centavos.
pub fn by_locality(
    amount: Money,
    localities: &[LocalityAllocation],
) -> Result<Vec<Money>, DecimalError> {
    let zero = Money::new(crate::decimal::ExactDecimal::ZERO)?;
    let negative = amount.value().is_negative();
    let weights = localities
        .iter()
        .enumerate()
        .map(|(i, l)| AllocationWeight {
            id: i.to_string(),
            position: u32::try_from(i).unwrap_or(u32::MAX),
            weight: l.percentage,
        })
        .collect::<Vec<_>>();
    let size = if negative { sub(zero, amount)? } else { amount };
    allocate_money(size, &weights)?
        .parts
        .into_iter()
        .map(|p| {
            let part = Money::new(p.value)?;
            if negative { sub(zero, part) } else { Ok(part) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finance::add;

    #[test]
    fn familiar_words_find_the_task_without_accents() {
        for (query, path) in [
            ("medicao", "/privado/medicoes"),
            ("Nota fiscal", "/privado/financeiro"),
            ("rescisão", "/privado/encerramento"),
            ("chamado", "/privado/manutencao"),
            ("aprovar", "/privado/decisoes"),
            ("RDO", "/privado/diario"),
        ] {
            assert_eq!(find_tasks(query)[0].path, path, "{query}");
        }
        assert!(find_tasks("").is_empty());
        assert!(find_tasks("xyz medicao").is_empty());
        let mut keys = TASKS.iter().map(|t| t.key).collect::<Vec<_>>();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), TASKS.len());
        assert!(TASKS.iter().all(|t| folded(t.words) == t.words));
    }

    #[test]
    fn municipal_shares_add_up_to_the_work_even_when_negative() {
        let place = |name: &str, percentage: &str| LocalityAllocation {
            municipality: name.into(),
            uf: "SC".into(),
            percentage: percentage.parse().unwrap(),
            dimension: "0".parse().unwrap(),
        };
        let places = [
            place("A", "33.333333"),
            place("B", "33.333333"),
            place("C", "33.333334"),
        ];
        for total in ["100.00", "-100.00", "0.01", "0"] {
            let total: Money = total.parse().unwrap();
            let parts = by_locality(total, &places).unwrap();
            let sum = parts.into_iter().reduce(|a, b| add(a, b).unwrap()).unwrap();
            assert_eq!(sum.value(), total.value());
        }
    }

    #[test]
    fn columns_marked_as_sums_exist_and_filters_are_checked() {
        for kind in ReportKind::ALL {
            let n = kind.columns().len();
            assert!(kind.summed().iter().all(|i| *i < n) && kind.nature().is_none_or(|i| i < n));
        }
        let mut f = ReportFilter::new(ReportKind::Diary);
        f.from = Some("2030-02-01".parse().unwrap());
        f.to = Some("2030-01-01".parse().unwrap());
        assert_eq!(f.validate(), Err(ReportError::Period));
    }
}
