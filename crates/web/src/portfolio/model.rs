//! Estado da carteira. Campos ficam só na memória desta aba e são mantidos quando o
//! servidor recusa, para a pessoa corrigir e enviar de novo. A soma do rateio e as
//! coordenadas são conferidas com o mesmo código do servidor antes do envio; o servidor
//! confere de novo.
use crate::prototype::encode_query as encode;
use canteiro_contracts::portfolio::*;
use canteiro_domain::portfolio::{
    self as rules, AllocationInput, AssetKind, CoordinateOrigin, DimensionUnit, SegmentInput,
    Tenure, WorkNature,
};
use leptos::prelude::*;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

fn unavailable() -> Failure {
    Failure {
        code: "network_unavailable".into(),
        message: "Não foi possível confirmar a resposta do servidor. Os campos continuam preenchidos; tente de novo. A mesma operação não é registrada duas vezes.".into(),
    }
}

pub(super) fn later(action: impl FnOnce() + 'static) {
    #[cfg(feature = "hydrate")]
    request_animation_frame(action);
    #[cfg(not(feature = "hydrate"))]
    let _ = action;
}

type Done = Box<dyn FnOnce(Portfolio, &PortfolioResponse)>;

/// Campos do cadastro da obra (também usados na criação).
pub(super) const WORK_FIELDS: [&str; 17] = [
    "pf-name",
    "pf-nature",
    "pf-code",
    "pf-enterprise",
    "pf-cost-center",
    "pf-description",
    "pf-road",
    "pf-dimension",
    "pf-unit",
    "pf-uf",
    "pf-municipality",
    "pf-cep",
    "pf-street",
    "pf-number",
    "pf-district",
    "pf-latitude",
    "pf-longitude",
];

#[derive(Clone, Copy)]
pub(super) struct Portfolio {
    pub state: RwSignal<Option<PortfolioState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub tab: RwSignal<&'static str>,
    pub vals: RwSignal<BTreeMap<&'static str, String>>,
    pub open: RwSignal<Option<String>>,
    /// Formulário do cadastro aberto para a obra e versão indicadas (ou criação).
    pub editing: RwSignal<Option<(String, i64)>>,
    pub segments: RwSignal<Vec<SegmentInput>>,
    pub lines: RwSignal<Vec<AllocationInput>>,
    /// Municípios carregados por UF, para as listas de escolha.
    pub towns: RwSignal<BTreeMap<String, Vec<MunicipalityOption>>>,
    pub enterprise_editing: RwSignal<Option<(String, i64)>>,
    pub asset_editing: RwSignal<Option<(String, i64)>>,
    owner: RwSignal<Option<(String, String)>>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Portfolio {
    pub fn new() -> Self {
        let active = Arc::new(AtomicBool::new(true));
        on_cleanup({
            let active = Arc::clone(&active);
            move || active.store(false, Ordering::Release)
        });
        Self {
            state: RwSignal::new(None),
            csrf: RwSignal::new(String::new()),
            ready: RwSignal::new(false),
            busy: RwSignal::new(false),
            error: RwSignal::new(None),
            message: RwSignal::new(String::new()),
            tab: RwSignal::new("panel"),
            vals: RwSignal::new(Self::initial()),
            open: RwSignal::new(None),
            editing: RwSignal::new(None),
            segments: RwSignal::new(vec![]),
            lines: RwSignal::new(vec![]),
            towns: RwSignal::new(BTreeMap::new()),
            enterprise_editing: RwSignal::new(None),
            asset_editing: RwSignal::new(None),
            owner: RwSignal::new(None),
            key: StoredValue::new(None),
            active: StoredValue::new(active),
        }
    }

    /// O vínculo começa por contrato, a única opção para quem não administra a empresa.
    fn initial() -> BTreeMap<&'static str, String> {
        BTreeMap::from([("pf-link-kind", "contract".to_owned())])
    }

    pub fn get(self, id: &'static str) -> String {
        self.vals.with(|m| m.get(id).cloned().unwrap_or_default())
    }
    pub fn take(self, id: &'static str) -> String {
        self.vals
            .with_untracked(|m| m.get(id).cloned().unwrap_or_default())
    }
    pub fn set(self, id: &'static str, value: String) {
        self.vals.update(|m| {
            m.insert(id, value);
        });
    }
    fn clear(self, ids: &[&'static str]) {
        self.vals.update(|m| {
            for id in ids {
                m.remove(id);
            }
        });
    }
    fn flag(self, id: &'static str) -> bool {
        self.take(id) == "true"
    }

    pub fn permissions(self) -> PortfolioPermissions {
        self.state
            .with(|s| s.as_ref().map(|s| s.permissions.clone()))
            .unwrap_or_default()
    }
    pub fn detail(self) -> Option<WorkDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.detail.clone()))
    }

    /// Há algo digitado que se perderia ao sair da página.
    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.editing.get_untracked().is_some()
            || self.vals.with_untracked(|m| {
                m.iter().any(|(id, v)| {
                    !v.trim().is_empty()
                        && !id.starts_with("pf-filter")
                        && !matches!(*id, "pf-link-kind" | "pf-towns-uf")
                })
            })
    }

    fn accept(self, response: PortfolioResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.vals.set(Self::initial());
            self.editing.set(None);
            self.segments.set(vec![]);
            self.lines.set(vec![]);
            self.towns.set(BTreeMap::new());
            self.key.set_value(None);
        }
        self.owner.set(owner);
        let opened = state.detail.as_ref().map(|d| d.row.id.clone());
        // Um cadastro aberto de outra obra não vale mais; a criação continua aberta.
        if self
            .editing
            .get_untracked()
            .is_some_and(|(id, _)| !id.is_empty() && Some(&id) != opened.as_ref())
        {
            self.editing.set(None);
        }
        // Trechos e rateio gravados viram o ponto de partida só quando a obra aberta ou a
        // revisão gravada muda; outras respostas não apagam linhas em edição.
        let key = |d: &WorkDetail| {
            (
                d.row.id.clone(),
                d.segments_revision,
                d.allocation.as_ref().map(|a| a.revision),
            )
        };
        let before = self
            .state
            .with_untracked(|s| s.as_ref().and_then(|s| s.detail.as_ref().map(key)));
        if let Some(d) = &state.detail
            && before != Some(key(d))
        {
            self.segments.set(d.segments.clone());
            self.lines.set(
                d.allocation
                    .as_ref()
                    .map(|a| a.lines.clone())
                    .unwrap_or_default(),
            );
        }
        self.open.set(opened);
        let mut by_uf: BTreeMap<String, Vec<MunicipalityOption>> = BTreeMap::new();
        for m in &state.municipalities {
            by_uf.entry(m.uf.clone()).or_default().push(m.clone());
        }
        self.towns.update(|t| {
            for (uf, list) in by_uf {
                let entry = t.entry(uf).or_default();
                for m in list {
                    if !entry.iter().any(|e| e.code == m.code) {
                        entry.push(m);
                    }
                }
            }
        });
        self.csrf.set(response.csrf);
        self.state.set(Some(state));
        self.ready.set(true);
    }

    fn failed(self, error: Failure) {
        if error.code == "session_expired" {
            self.ready.set(false);
            self.state.set(None);
        }
        if error.code == "operation_key_reused" {
            self.key.set_value(None);
        }
        if error.code == "work_unavailable" {
            self.open.set(None);
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed" | "csrf_invalid" | "version_conflict" | "work_unavailable"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("pf-feedback"));
        if reload {
            self.load(false);
        }
    }

    fn query(self) -> String {
        let mut out = String::new();
        let pairs = [
            ("busca", self.take("pf-filter-text")),
            ("natureza", self.take("pf-filter-nature")),
            ("uf", self.take("pf-filter-uf")),
            ("empreendimento", self.take("pf-filter-enterprise")),
            ("ativo", self.take("pf-filter-asset")),
            (
                "sem_localizacao",
                if self.flag("pf-filter-unlocated") {
                    "true".into()
                } else {
                    String::new()
                },
            ),
            (
                "pendentes",
                if self.flag("pf-filter-pending") {
                    "true".into()
                } else {
                    String::new()
                },
            ),
            ("obra", self.open.get_untracked().unwrap_or_default()),
            ("inicio", self.take("pf-filter-offset")),
        ];
        for (key, value) in pairs {
            if value.is_empty() {
                continue;
            }
            out.push(if out.is_empty() { '?' } else { '&' });
            out.push_str(key);
            out.push('=');
            out.push_str(&encode(&value));
        }
        out
    }

    pub fn load(self, announce: bool) {
        let active = self.active.get_value();
        let path = format!("/api/carteira/contexto{}", self.query());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request::<PortfolioResponse>(&path, None, None, None).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.accept(response);
                    if announce {
                        self.error.set(None);
                        self.message
                            .set("Carteira atualizada. Nenhuma operação foi reenviada.".into());
                    }
                }
                Err(error) if error.code == "network_unavailable" && !announce => {
                    self.ready.set(false);
                }
                Err(error) => self.failed(error),
            }
        });
    }

    /// Carrega os municípios de uma UF para as listas de escolha.
    pub fn load_towns(self, uf: String) {
        if uf.is_empty() || self.towns.with_untracked(|t| t.contains_key(&uf)) {
            return;
        }
        let active = self.active.get_value();
        leptos::task::spawn_local(async move {
            let path = format!("/api/carteira/municipios?uf={}", encode(&uf));
            let result = request::<Vec<MunicipalityOption>>(&path, None, None, None).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            match result {
                Ok(list) => {
                    if list.is_empty() {
                        self.error.set(Some(Failure {
                            code: "no_towns".into(),
                            message: format!("A tabela de municípios desta instalação ainda não tem municípios de {uf}. Peça ao responsável pela instalação a carga da tabela oficial."),
                        }));
                    }
                    self.towns.update(|t| {
                        t.insert(uf, list);
                    });
                }
                Err(error) => self.failed(error),
            }
        });
    }

    pub fn open_work(self, id: String) {
        self.open.set(Some(id));
        self.editing.set(None);
        self.tab.set("works");
        self.load(false);
        later(|| super::focus("pf-detail-title"));
    }

    fn context(self) -> Option<PortfolioContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(PortfolioContext {
                organization_id: s.organization.as_ref()?.id.clone(),
                context_version: s.context_version,
            })
        })
    }

    pub fn local_error(self, message: &str, target: &'static str) {
        self.message.set(String::new());
        self.error.set(Some(Failure {
            code: "invalid_input".into(),
            message: message.into(),
        }));
        later(move || super::focus(target));
    }

    /// Repete a chave somente para o mesmo conteúdo (nova tentativa após falha de rede).
    fn key_for(self, command: &PortfolioCommand) -> Option<String> {
        let body = serde_json::to_string(command).ok()?;
        if let Some((saved, key)) = self.key.get_value()
            && saved == body
        {
            return Some(key);
        }
        let key = new_key()?;
        self.key.set_value(Some((body, key.clone())));
        Some(key)
    }

    fn send(self, build: fn(PortfolioContext, Portfolio) -> Option<PortfolioCommand>, done: Done) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(context) = self.context() else {
            return;
        };
        let Some(command) = build(context, self) else {
            return;
        };
        let key = self.key_for(&command);
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let path = format!("/api/carteira/comando{}", self.query());
        leptos::task::spawn_local(async move {
            let body = serde_json::to_string(&command).ok();
            let result =
                request::<PortfolioResponse>(&path, body, Some(&csrf), key.as_deref()).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.key.set_value(None);
                    done(self, &response);
                    let message = response.message.clone();
                    self.accept(response);
                    if !message.is_empty() {
                        self.message.set(message);
                        later(|| super::focus("pf-feedback"));
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    fn location(self) -> LocationInput {
        LocationInput {
            municipality: self.take("pf-municipality"),
            cep: self.take("pf-cep"),
            street: self.take("pf-street"),
            number: self.take("pf-number"),
            district: self.take("pf-district"),
            latitude: self.take("pf-latitude"),
            longitude: self.take("pf-longitude"),
            origin: CoordinateOrigin::parse(&self.take("pf-origin")),
            confirm_outside_brazil: self.flag("pf-outside"),
        }
    }

    fn work_input(self) -> WorkInput {
        WorkInput {
            nature: WorkNature::parse(&self.take("pf-nature")),
            code: self.take("pf-code"),
            enterprise_id: self.take("pf-enterprise"),
            cost_center_id: self.take("pf-cost-center"),
            description: self.take("pf-description"),
            road: self.take("pf-road"),
            dimension: self.take("pf-dimension"),
            dimension_unit: DimensionUnit::parse(&self.take("pf-unit")),
            location: self.location(),
        }
    }

    /// Abre o formulário da obra com os valores gravados, ou vazio para criar.
    pub fn edit_work(self, detail: Option<&WorkDetail>) {
        self.clear(&WORK_FIELDS);
        self.clear(&["pf-origin", "pf-outside"]);
        match detail {
            Some(d) => {
                let i = &d.input;
                for (id, value) in [
                    (
                        "pf-nature",
                        i.nature.map(|n| n.as_str().to_owned()).unwrap_or_default(),
                    ),
                    ("pf-code", i.code.clone()),
                    ("pf-enterprise", i.enterprise_id.clone()),
                    ("pf-cost-center", i.cost_center_id.clone()),
                    ("pf-description", i.description.clone()),
                    ("pf-road", i.road.clone()),
                    ("pf-dimension", i.dimension.clone()),
                    (
                        "pf-unit",
                        i.dimension_unit
                            .map(|u| u.as_str().to_owned())
                            .unwrap_or_default(),
                    ),
                    (
                        "pf-uf",
                        rules::uf_of(&i.location.municipality)
                            .unwrap_or_default()
                            .to_owned(),
                    ),
                    ("pf-municipality", i.location.municipality.clone()),
                    ("pf-cep", i.location.cep.clone()),
                    ("pf-street", i.location.street.clone()),
                    ("pf-number", i.location.number.clone()),
                    ("pf-district", i.location.district.clone()),
                    ("pf-latitude", i.location.latitude.clone()),
                    ("pf-longitude", i.location.longitude.clone()),
                    (
                        "pf-origin",
                        i.location
                            .origin
                            .map(|o| o.as_str().to_owned())
                            .unwrap_or_default(),
                    ),
                ] {
                    self.set(id, value);
                }
                self.editing.set(Some((d.row.id.clone(), d.version)));
            }
            None => self.editing.set(Some((String::new(), 0))),
        }
        later(|| super::focus("pf-editor-title"));
    }

    /// Mesmas regras do servidor antes de enviar: natureza, dimensão e coordenadas.
    fn check_work(self) -> bool {
        let input = self.work_input();
        let Some(nature) = input.nature else {
            self.local_error(
                "Escolha a natureza da obra: edificação, obra linear ou outra.",
                "pf-nature",
            );
            return false;
        };
        if let Err(e) = rules::dimension(&input.dimension, input.dimension_unit, nature) {
            self.local_error(&e.to_string(), "pf-dimension");
            return false;
        }
        let l = &input.location;
        if let Err(e) = rules::located(
            &l.latitude,
            &l.longitude,
            l.origin,
            l.confirm_outside_brazil,
        ) {
            self.local_error(&e.to_string(), "pf-latitude");
            return false;
        }
        true
    }

    pub fn save_work(self) {
        let creating = self
            .editing
            .get_untracked()
            .is_some_and(|(id, _)| id.is_empty());
        if creating && self.take("pf-name").trim().chars().count() < 2 {
            return self.local_error("Informe o nome da obra com 2 a 160 caracteres.", "pf-name");
        }
        if !self.check_work() {
            return;
        }
        self.send(
            |context, p| {
                let (id, version) = p.editing.get_untracked()?;
                Some(if id.is_empty() {
                    PortfolioCommand::CreateWork {
                        context,
                        name: p.take("pf-name"),
                        work: p.work_input(),
                    }
                } else {
                    PortfolioCommand::UpdateWork {
                        context,
                        work_id: id,
                        expected_version: version,
                        work: p.work_input(),
                    }
                })
            },
            Box::new(|p, r| {
                p.clear(&WORK_FIELDS);
                p.clear(&["pf-origin", "pf-outside"]);
                p.editing.set(None);
                // Obra criada: abre o detalhe depois que a resposta for aplicada.
                p.tab.set("works");
                if r.state.detail.is_none()
                    && let Some(id) = r.subject.clone()
                {
                    later(move || p.open_work(id));
                } else {
                    later(|| super::focus("pf-detail-title"));
                }
            }),
        );
    }

    /// Soma atual do rateio para exibir enquanto a pessoa digita.
    pub fn allocation_status(self) -> Result<String, String> {
        let detail = self.detail().ok_or_else(String::new)?;
        let total = if detail.input.dimension.is_empty() {
            None
        } else {
            rules::parse_number(&detail.input.dimension)
        };
        let lines = self.lines.get();
        if lines.is_empty() {
            return Err("Acrescente ao menos um município.".into());
        }
        match rules::check_allocation(&lines, total) {
            Err(e) => Err(e.to_string()),
            Ok((_, status)) => {
                let sum = format!("Soma: {}%", rules::display(status.percent_sum));
                let dims = status
                    .dimension_sum
                    .map(|d| {
                        format!(
                            " e {} {}",
                            rules::display(d),
                            detail.input.dimension_unit.map_or("", DimensionUnit::label)
                        )
                    })
                    .unwrap_or_default();
                match status.gap_text(detail.input.dimension_unit) {
                    None => Ok(format!("{sum}{dims}. O rateio fecha.")),
                    Some(gap) => Err(format!("{sum}{dims}: {gap}.")),
                }
            }
        }
    }

    pub fn suggest(self) {
        let dims: Vec<_> = self
            .lines
            .get_untracked()
            .iter()
            .map(|l| rules::parse_number(&l.dimension))
            .collect();
        match dims.into_iter().collect::<Option<Vec<_>>>().map(|d| rules::suggest_percentages(&d)) {
            Some(Ok(parts)) => {
                self.lines.update(|lines| {
                    for (line, part) in lines.iter_mut().zip(parts) {
                        line.percent = rules::display(part).replace('.', "");
                    }
                });
                self.message.set("Percentuais calculados pelas dimensões. Confira e grave o rateio.".into());
            }
            _ => self.local_error(
                "Para calcular os percentuais, informe dimensões maiores que zero em todas as linhas.",
                "pf-allocation",
            ),
        }
    }

    pub fn save_allocation(self) {
        if let Err(text) = self.allocation_status() {
            return self.local_error(
                &format!("O rateio não fecha. {text} Ajuste as linhas antes de gravar."),
                "pf-allocation",
            );
        }
        self.send(
            |context, p| {
                let d = p.detail()?;
                Some(PortfolioCommand::SaveAllocation {
                    context,
                    work_id: d.row.id,
                    expected_version: d.version,
                    lines: p.lines.get_untracked(),
                })
            },
            Box::new(|_, _| {}),
        );
    }

    pub fn save_segments(self) {
        let nature = self
            .detail()
            .and_then(|d| d.input.nature)
            .unwrap_or(WorkNature::Other);
        if let Err(e) = rules::check_segments(nature, &self.segments.get_untracked()) {
            return self.local_error(&e.to_string(), "pf-segments");
        }
        self.send(
            |context, p| {
                let d = p.detail()?;
                Some(PortfolioCommand::SaveSegments {
                    context,
                    work_id: d.row.id,
                    expected_version: d.version,
                    segments: p.segments.get_untracked(),
                })
            },
            Box::new(|_, _| {}),
        );
    }

    pub fn link(self) {
        if self.take("pf-link-target").is_empty() {
            return self.local_error(
                "Escolha o ativo ou o contrato a vincular.",
                "pf-link-target",
            );
        }
        self.send(
            |context, p| {
                Some(PortfolioCommand::Link {
                    context,
                    work_id: p.open.get_untracked()?,
                    expected_version: p.detail()?.version,
                    kind: if p.take("pf-link-kind") == "asset" {
                        LinkKind::Asset
                    } else {
                        LinkKind::Contract
                    },
                    target_id: p.take("pf-link-target"),
                })
            },
            Box::new(|p, _| p.clear(&["pf-link-target"])),
        );
    }

    pub fn end_link(self, link: String) {
        if self.take("pf-end-reason").trim().chars().count() < 3 {
            return self.local_error("Informe o motivo do encerramento com ao menos 3 caracteres. Ele fica no histórico.", "pf-end-reason");
        }
        self.set("pf-end-target", link);
        self.send(
            |context, p| {
                let target = p.take("pf-end-target");
                let work = p.open.get_untracked()?;
                let detail = p.detail()?;
                let expected_version = detail.version;
                Some(if detail.external_ids.iter().any(|x| x.id == target) {
                    PortfolioCommand::EndExternalId {
                        context,
                        work_id: work,
                        expected_version,
                        external_id: target,
                        reason: p.take("pf-end-reason"),
                    }
                } else {
                    PortfolioCommand::EndLink {
                        context,
                        work_id: work,
                        expected_version,
                        link_id: target,
                        reason: p.take("pf-end-reason"),
                    }
                })
            },
            Box::new(|p, _| p.clear(&["pf-end-reason", "pf-end-target"])),
        );
    }

    pub fn add_external(self) {
        if self.take("pf-ext-system").trim().chars().count() < 2
            || self.take("pf-ext-value").trim().is_empty()
        {
            return self.local_error(
                "Informe o sistema de origem e o código nesse sistema.",
                "pf-ext-system",
            );
        }
        self.send(
            |context, p| {
                Some(PortfolioCommand::AddExternalId {
                    context,
                    work_id: p.open.get_untracked()?,
                    expected_version: p.detail()?.version,
                    system: p.take("pf-ext-system"),
                    value: p.take("pf-ext-value"),
                })
            },
            Box::new(|p, _| p.clear(&["pf-ext-system", "pf-ext-value"])),
        );
    }

    pub fn save_cost_center(self) {
        self.send(
            |context, p| {
                Some(PortfolioCommand::CreateCostCenter {
                    context,
                    code: p.take("pf-cc-code"),
                    name: p.take("pf-cc-name"),
                })
            },
            Box::new(|p, _| p.clear(&["pf-cc-code", "pf-cc-name"])),
        );
    }

    pub fn edit_enterprise(self, e: &EnterpriseView) {
        for (id, value) in [
            ("pf-ent-title", e.input.title.clone()),
            ("pf-ent-code", e.input.code.clone()),
            ("pf-ent-client", e.input.client_party_id.clone()),
            ("pf-ent-cost-center", e.input.cost_center_id.clone()),
            ("pf-ent-description", e.input.description.clone()),
        ] {
            self.set(id, value);
        }
        self.enterprise_editing.set(Some((e.id.clone(), e.version)));
        later(|| super::focus("pf-ent-title"));
    }

    pub fn save_enterprise(self) {
        self.send(
            |context, p| {
                let enterprise = EnterpriseInput {
                    title: p.take("pf-ent-title"),
                    code: p.take("pf-ent-code"),
                    client_party_id: p.take("pf-ent-client"),
                    cost_center_id: p.take("pf-ent-cost-center"),
                    description: p.take("pf-ent-description"),
                };
                Some(match p.enterprise_editing.get_untracked() {
                    Some((id, version)) => PortfolioCommand::UpdateEnterprise {
                        context,
                        enterprise_id: id,
                        expected_version: version,
                        enterprise,
                    },
                    None => PortfolioCommand::CreateEnterprise {
                        context,
                        enterprise,
                    },
                })
            },
            Box::new(|p, _| {
                p.clear(&[
                    "pf-ent-title",
                    "pf-ent-code",
                    "pf-ent-client",
                    "pf-ent-cost-center",
                    "pf-ent-description",
                ]);
                p.enterprise_editing.set(None);
            }),
        );
    }

    pub fn edit_asset(self, a: &AssetView) {
        let l = &a.input.location;
        for (id, value) in [
            ("pf-asset-name", a.input.name.clone()),
            (
                "pf-asset-kind",
                a.input
                    .kind
                    .map(|k| k.as_str().to_owned())
                    .unwrap_or_default(),
            ),
            (
                "pf-asset-tenure",
                a.input
                    .tenure
                    .map(|t| t.as_str().to_owned())
                    .unwrap_or_default(),
            ),
            ("pf-asset-holder", a.input.holder_party_id.clone()),
            (
                "pf-asset-uf",
                rules::uf_of(&l.municipality).unwrap_or_default().to_owned(),
            ),
            ("pf-asset-municipality", l.municipality.clone()),
            ("pf-asset-latitude", l.latitude.clone()),
            ("pf-asset-longitude", l.longitude.clone()),
            (
                "pf-asset-origin",
                l.origin.map(|o| o.as_str().to_owned()).unwrap_or_default(),
            ),
        ] {
            self.set(id, value);
        }
        self.asset_editing.set(Some((a.id.clone(), a.version)));
        later(|| super::focus("pf-asset-name"));
    }

    pub fn save_asset(self) {
        if let Err(e) = rules::located(
            &self.take("pf-asset-latitude"),
            &self.take("pf-asset-longitude"),
            CoordinateOrigin::parse(&self.take("pf-asset-origin")),
            true,
        ) {
            return self.local_error(&e.to_string(), "pf-asset-latitude");
        }
        self.send(
            |context, p| {
                let asset = AssetInput {
                    name: p.take("pf-asset-name"),
                    kind: AssetKind::parse(&p.take("pf-asset-kind")),
                    tenure: Tenure::parse(&p.take("pf-asset-tenure")),
                    holder_party_id: p.take("pf-asset-holder"),
                    location: LocationInput {
                        municipality: p.take("pf-asset-municipality"),
                        latitude: p.take("pf-asset-latitude"),
                        longitude: p.take("pf-asset-longitude"),
                        origin: CoordinateOrigin::parse(&p.take("pf-asset-origin")),
                        confirm_outside_brazil: p.flag("pf-asset-outside"),
                        ..LocationInput::default()
                    },
                };
                Some(match p.asset_editing.get_untracked() {
                    Some((id, version)) => PortfolioCommand::UpdateAsset {
                        context,
                        asset_id: id,
                        expected_version: version,
                        asset,
                    },
                    None => PortfolioCommand::CreateAsset { context, asset },
                })
            },
            Box::new(|p, _| {
                p.clear(&[
                    "pf-asset-name",
                    "pf-asset-kind",
                    "pf-asset-tenure",
                    "pf-asset-holder",
                    "pf-asset-uf",
                    "pf-asset-municipality",
                    "pf-asset-latitude",
                    "pf-asset-longitude",
                    "pf-asset-origin",
                    "pf-asset-outside",
                ]);
                p.asset_editing.set(None);
            }),
        );
    }
}

fn new_key() -> Option<String> {
    #[cfg(feature = "hydrate")]
    {
        web_sys::window()
            .and_then(|w| w.crypto().ok())
            .map(|c| c.random_uuid())
    }
    #[cfg(not(feature = "hydrate"))]
    {
        None
    }
}

async fn request<T: DeserializeOwned>(
    path: &str,
    body: Option<String>,
    csrf: Option<&str>,
    key: Option<&str>,
) -> Result<T, Failure> {
    #[cfg(feature = "hydrate")]
    {
        use wasm_bindgen::{JsCast, JsValue};
        use wasm_bindgen_futures::JsFuture;
        let window = web_sys::window().ok_or_else(unavailable)?;
        let options = web_sys::RequestInit::new();
        options.set_method(if body.is_some() { "POST" } else { "GET" });
        options.set_credentials(web_sys::RequestCredentials::SameOrigin);
        options.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(20_000)));
        let headers = web_sys::Headers::new().map_err(|_| unavailable())?;
        let mut pairs = vec![("Accept", "application/json")];
        if body.is_some() {
            pairs.push(("Content-Type", "application/json"));
        }
        if let Some(csrf) = csrf {
            pairs.push(("X-CSRF-Token", csrf));
        }
        if let Some(key) = key {
            pairs.push(("Idempotency-Key", key));
        }
        for (name, value) in pairs {
            headers.set(name, value).map_err(|_| unavailable())?;
        }
        if let Some(body) = &body {
            options.set_body(&JsValue::from_str(body));
        }
        options.set_headers(&headers);
        let response = JsFuture::from(window.fetch_with_str_and_init(path, &options))
            .await
            .map_err(|_| unavailable())?
            .dyn_into::<web_sys::Response>()
            .map_err(|_| unavailable())?;
        let text = JsFuture::from(response.text().map_err(|_| unavailable())?)
            .await
            .map_err(|_| unavailable())?
            .as_string()
            .ok_or_else(unavailable)?;
        if response.ok() {
            serde_json::from_str(&text).map_err(|_| unavailable())
        } else {
            Err(serde_json::from_str(&text).unwrap_or_else(|_| unavailable()))
        }
    }
    #[cfg(not(feature = "hydrate"))]
    {
        let _ = (path, body, csrf, key);
        Err(unavailable())
    }
}
