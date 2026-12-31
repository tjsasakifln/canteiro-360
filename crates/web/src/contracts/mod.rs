//! Contratos, partes, regime e vigência (issue 23). A tela mostra o que o servidor liberou
//! e monta os pedidos; código, prazo, valor calculado, diferença, pendências, alçada e
//! segregação vêm prontos do servidor, que confere tudo de novo em cada ato.
use crate::prototype::encode_query as encode;
use crate::quotations::focus;
use crate::quotations::model::{Failure, later, new_key, request};
use canteiro_contracts::contracts::*;
use canteiro_contracts::forms::format_decimal_pt_br as br;
use canteiro_contracts::forms::{DecimalKind, parse_decimal_pt_br};
use canteiro_contracts::parties::Choice;
use leptos::{ev, prelude::*};
use leptos_meta::Title;
use std::collections::BTreeMap;

mod measurement;
mod pause;
mod schedule;
mod services;
mod stages;
mod start_order;

#[derive(Clone, Copy)]
struct K {
    state: RwSignal<Option<ContractState>>,
    csrf: RwSignal<String>,
    ready: RwSignal<bool>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<Failure>>,
    message: RwSignal<String>,
    vals: RwSignal<BTreeMap<String, String>>,
    selected: RwSignal<String>,
    key: StoredValue<Option<(String, String)>>,
}

fn k() -> K {
    expect_context::<K>()
}

/// Data AAAA-MM-DD como DD/MM/AAAA.
fn day(v: &str) -> String {
    let p: Vec<&str> = v.split('-').collect();
    if p.len() == 3 {
        format!("{}/{}/{}", p[2], p[1], p[0])
    } else {
        v.to_owned()
    }
}

fn money(v: &str) -> String {
    if v.is_empty() {
        "Sem valor".into()
    } else {
        format!("R$ {}", br(v))
    }
}

impl K {
    fn get(self, id: &str) -> String {
        self.vals.with(|m| m.get(id).cloned().unwrap_or_default())
    }
    fn take(self, id: &str) -> String {
        self.vals
            .with_untracked(|m| m.get(id).cloned().unwrap_or_default())
    }
    fn set(self, id: String, value: String) {
        self.vals.update(|m| {
            m.insert(id, value);
        });
    }
    fn context(self) -> Option<ContractContext> {
        self.state.with_untracked(|s| {
            s.as_ref().and_then(|s| {
                s.organization.as_ref().map(|o| ContractContext {
                    organization_id: o.id.clone(),
                    context_version: s.context_version,
                })
            })
        })
    }
    fn path(self, end: &str) -> String {
        let id = self.selected.get_untracked();
        if end == "contexto" && !id.is_empty() {
            format!("/api/contratos/contexto?contrato={}", encode(&id))
        } else {
            format!("/api/contratos/{end}")
        }
    }
    fn take_response(self, r: ContractResponse) {
        self.selected
            .set(r.state.selected.clone().unwrap_or_default());
        self.csrf.set(r.csrf);
        self.state.set(Some(r.state));
        self.ready.set(true);
    }
    fn failed(self, error: Failure) {
        if error.code == "session_expired" {
            self.ready.set(false);
        }
        if error.code == "operation_key_reused" {
            self.key.set_value(None);
        }
        if error.code == "contract_unavailable" {
            self.selected.set(String::new());
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed"
                | "csrf_invalid"
                | "version_conflict"
                | "contract_unavailable"
                | "contract_exists"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| focus("ct-feedback"));
        if reload {
            self.load();
        }
    }
    fn load(self) {
        let path = self.path("contexto");
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let done = request::<ContractResponse>(&path, None, None, None).await;
            self.busy.set(false);
            match done {
                Ok(r) => self.take_response(r),
                Err(e) if e.code == "network_unavailable" => self.ready.set(false),
                Err(e) => self.failed(e),
            }
        });
    }
    fn open(self, id: String) {
        self.selected.set(id);
        self.vals
            .update(|m| m.retain(|k, _| !k.starts_with("ct-f-")));
        self.load();
        later(|| focus("ct-detail-heading"));
    }
    fn local_error(self, message: &str, target: &'static str) {
        self.message.set(String::new());
        self.error.set(Some(Failure {
            code: "invalid_input".into(),
            message: message.into(),
        }));
        later(move || focus(target));
    }
    fn post(self, command: ContractCommand, clear: impl Into<std::borrow::Cow<'static, str>>) {
        let clear: std::borrow::Cow<'static, str> = clear.into();
        if self.busy.get_untracked() {
            return;
        }
        let Ok(body) = serde_json::to_string(&command) else {
            return;
        };
        let key = match self.key.get_value() {
            Some((saved, key)) if saved == body => Some(key),
            _ => {
                let key = new_key();
                if let Some(k) = &key {
                    self.key.set_value(Some((body.clone(), k.clone())));
                }
                key
            }
        };
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let path = self.path("comando");
        leptos::task::spawn_local(async move {
            let done =
                request::<ContractResponse>(&path, Some(body), Some(&csrf), key.as_deref()).await;
            self.busy.set(false);
            match done {
                Ok(r) => {
                    self.key.set_value(None);
                    self.vals
                        .update(|m| m.retain(|k, _| !k.starts_with(clear.as_ref())));
                    self.message.set(r.message.clone());
                    self.take_response(r);
                    later(|| focus("ct-feedback"));
                }
                Err(e) => self.failed(e),
            }
        });
    }
    /// Comando sobre o contrato aberto, na versão que a tela mostra.
    fn act(
        self,
        make: impl FnOnce(ContractContext, String, i64) -> ContractCommand,
        clear: impl Into<std::borrow::Cow<'static, str>>,
    ) {
        let (Some(ctx), Some(d)) = (
            self.context(),
            self.state
                .with_untracked(|s| s.as_ref().and_then(|s| s.detail.clone())),
        ) else {
            return;
        };
        self.post(make(ctx, d.id, d.version), clear);
    }
}

fn input(id: &'static str, label: &'static str, kind: &'static str, value: String) -> AnyView {
    let k = k();
    let read = {
        let value = value.clone();
        move || {
            k.vals
                .with(|m| m.get(id).cloned().unwrap_or_else(|| value.clone()))
        }
    };
    let write = move |e: ev::Event| k.set(id.into(), event_target_value(&e));
    let control = if kind == "area" {
        view! { <textarea id=id rows="3" prop:value=read on:input=write disabled=move || k.busy.get()></textarea> }.into_any()
    } else {
        view! { <input id=id type=kind prop:value=read on:input=write disabled=move || k.busy.get()/> }.into_any()
    };
    view! { <div class="field"><label for=id>{label}</label>{control}</div> }.into_any()
}

fn select(id: &'static str, label: &'static str, options: Vec<Choice>, value: String) -> AnyView {
    let k = k();
    let read = move || {
        k.vals
            .with(|m| m.get(id).cloned().unwrap_or_else(|| value.clone()))
    };
    view! {
        <div class="field"><label for=id>{label}</label>
            <select id=id prop:value=read disabled=move || k.busy.get()
                on:change=move |e| k.set(id.into(), event_target_value(&e))>
                <option value="">"Escolha"</option>
                {options.into_iter().map(|c| view! { <option value=c.value>{c.label}</option> }).collect_view()}
            </select></div>
    }
    .into_any()
}

fn button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    act: impl Fn() + 'static,
) -> AnyView {
    let k = k();
    view! {
        <button type="button" id=id class=if primary { "primary-button" } else { "secondary-button" }
            disabled=move || k.busy.get() on:click=move |_| act()>{label}</button>
    }
    .into_any()
}

/// Valor digitado ou, sem digitação, o que o servidor tem.
fn typed(k: K, id: &str, server: &str) -> String {
    k.vals
        .with_untracked(|m| m.get(id).cloned())
        .unwrap_or_else(|| server.to_owned())
}

fn cover_from(k: K, c: &CoverInput) -> CoverInput {
    let t = |id: &str, v: &str| typed(k, &format!("ct-f-{id}"), v);
    // Valores digitados no formato brasileiro seguem ao servidor como texto canônico; o
    // que não for número segue como está e o servidor explica a recusa.
    let n = |id: &str, v: &str, kind: DecimalKind| {
        let raw = typed(k, &format!("ct-f-{id}"), &br(v));
        parse_decimal_pt_br(&raw, kind)
            .map(|p| p.canonical)
            .unwrap_or(raw)
    };
    CoverInput {
        perspective: t("perspective", &c.perspective),
        kind: t("kind", &c.kind),
        regime: t("regime", &c.regime),
        object: t("object", &c.object),
        external_reference: t("external_reference", &c.external_reference),
        counterparty_id: t("counterparty", &c.counterparty_id),
        proposal_date: t("proposal", &c.proposal_date),
        signature_date: t("signature", &c.signature_date),
        valid_from: t("valid_from", &c.valid_from),
        valid_to: t("valid_to", &c.valid_to),
        execution_start: t("execution_start", &c.execution_start),
        term_quantity: t("term_quantity", &c.term_quantity),
        term_unit: t("term_unit", &c.term_unit),
        declared_value: n("declared", &c.declared_value, DecimalKind::Money),
        readjust_kind: t("readjust_kind", &c.readjust_kind),
        readjust_index: t("readjust_index", &c.readjust_index),
        readjust_base_date: t("readjust_base", &c.readjust_base_date),
        readjust_months: t("readjust_months", &c.readjust_months),
        calendar_policy: t("calendar", &c.calendar_policy),
        retention_percent: n("retention", &c.retention_percent, DecimalKind::Percent),
        retention_basis: t("retention_basis", &c.retention_basis),
        maintenance_limit: n("maintenance", &c.maintenance_limit, DecimalKind::Money),
        deliverables: t("deliverables", &c.deliverables),
        fee_percent: n("fee", &c.fee_percent, DecimalKind::Percent),
        fee_base_contract_id: t("fee_base", &c.fee_base_contract_id),
        document_id: t("document", &c.document_id),
    }
}

fn list(s: &ContractState) -> AnyView {
    let k = k();
    let rows = s
        .contracts
        .iter()
        .map(|c| {
            let id = c.id.clone();
            let current = s.selected.as_deref() == Some(c.id.as_str());
            view! { <tr class:selected-row=current>
                <th scope="row"><button type="button" class="text-link" on:click=move |_| k.open(id.clone())>{c.code.clone()}</button></th>
                <td>{c.object.clone()}</td><td>{c.counterparty.clone()}</td><td>{c.state_label.clone()}</td>
                <td>{c.execution_label.clone()}</td><td>{c.declared_value.clone()}</td></tr> }
        })
        .collect_view();
    let empty = s.contracts.is_empty();
    view! {
        <section class="parties-part" aria-labelledby="ct-list-heading">
            <h2 id="ct-list-heading">"Contratos que você consulta"</h2>
            <p hidden=!empty>"Nenhum contrato visível. Você vê só os contratos em cuja referência tem permissão de consulta."</p>
            <div class="tc-table-wrap" hidden=empty><table class="tc-table"><caption class="visually-hidden">"Contratos"</caption>
                <thead><tr><th scope="col">"Código"</th><th scope="col">"Objeto"</th><th scope="col">"Outra parte"</th><th scope="col">"Instrumento"</th><th scope="col">"Situação"</th><th scope="col">"Valor informado"</th></tr></thead>
                <tbody>{rows}</tbody></table></div>
        </section>
    }
    .into_any()
}

fn create(s: &ContractState) -> AnyView {
    let k = k();
    if s.creatable.is_empty() {
        return ().into_any();
    }
    let submit = move || {
        let Some(context) = k.context() else { return };
        let contract_id = k.take("ct-n-ref");
        if contract_id.is_empty() {
            k.local_error("Escolha a referência do contrato.", "ct-n-ref");
            return;
        }
        k.post(
            ContractCommand::Create {
                context,
                contract_id: contract_id.clone(),
                perspective: k.take("ct-n-perspective"),
                kind: k.take("ct-n-kind"),
                regime: k.take("ct-n-regime"),
                object: k.take("ct-n-object"),
            },
            "ct-n-",
        );
        k.selected.set(contract_id);
    };
    view! {
        <section class="parties-part" aria-labelledby="ct-new-heading">
            <h2 id="ct-new-heading">"Abrir rascunho de contrato"</h2>
            <p>"O rascunho recebe código próprio e não autoriza execução, medição nem faturamento. A formalização é ato separado, de outra pessoa com alçada."</p>
            <div class="form-grid">
                {select("ct-n-ref", "Referência do contrato", s.creatable.clone(), String::new())}
                {select("ct-n-perspective", "Perspectiva", s.perspectives.clone(), String::new())}
                {select("ct-n-kind", "Tipo de contrato", s.kinds.clone(), String::new())}
                {select("ct-n-regime", "Regime", s.regimes.clone(), String::new())}
                {input("ct-n-object", "Objeto", "area", String::new())}
            </div>
            <div class="form-actions">{button("ct-n-save", "Abrir rascunho", true, submit)}</div>
        </section>
    }
    .into_any()
}

fn cover_form(s: &ContractState, d: &ContractDetail) -> AnyView {
    let k = k();
    let c = d.cover.clone();
    let parties: Vec<Choice> = s
        .parties
        .iter()
        .map(|p| Choice {
            value: p.id.clone(),
            label: match &p.document {
                Some(doc) => format!("{} ({doc})", p.name),
                None => p.name.clone(),
            },
        })
        .collect();
    let documents: Vec<Choice> = d
        .documents
        .iter()
        .map(|x| Choice {
            value: x.id.clone(),
            label: x.label.clone(),
        })
        .collect();
    let kind_now = {
        let c = c.clone();
        move || typed(k, "ct-f-kind", &c.kind)
    };
    let (k1, k2, k3) = (kind_now.clone(), kind_now.clone(), kind_now);
    let readjust = {
        let c = c.clone();
        move || {
            k.get("ct-f-readjust_kind").is_empty() && c.readjust_kind == "index"
                || k.get("ct-f-readjust_kind") == "index"
        }
    };
    let save = {
        let c = c.clone();
        move || {
            let cover = cover_from(k, &c);
            k.act(
                move |context, contract_id, expected_version| ContractCommand::SaveCover {
                    context,
                    contract_id,
                    expected_version,
                    cover: Box::new(cover),
                },
                "ct-f-",
            )
        }
    };
    view! {
        <section class="parties-part" aria-labelledby="ct-cover-heading">
            <h3 id="ct-cover-heading">"Capa do contrato"</h3>
            <p>"Datas no calendário de Brasília. O fim da execução é calculado: prazo em dias conta do dia seguinte ao início; em meses, cai no mesmo dia do mês final ou no último dia do mês, se ele não existir."</p>
            <div class="form-grid">
                {select("ct-f-perspective", "Perspectiva", s.perspectives.clone(), c.perspective.clone())}
                {select("ct-f-kind", "Tipo de contrato", s.kinds.clone(), c.kind.clone())}
                {select("ct-f-regime", "Regime", s.regimes.clone(), c.regime.clone())}
                {input("ct-f-object", "Objeto", "area", c.object.clone())}
                {input("ct-f-external_reference", "Referência externa (opcional)", "text", c.external_reference.clone())}
                {select("ct-f-counterparty", "Outra parte (cliente na receita, fornecedor na despesa)", parties, c.counterparty_id.clone())}
                {input("ct-f-proposal", "Data da proposta", "date", c.proposal_date.clone())}
                {input("ct-f-signature", "Data de assinatura", "date", c.signature_date.clone())}
                {input("ct-f-valid_from", "Início da vigência", "date", c.valid_from.clone())}
                {input("ct-f-valid_to", "Fim da vigência", "date", c.valid_to.clone())}
                {input("ct-f-execution_start", "Início da execução", "date", c.execution_start.clone())}
                {input("ct-f-term_quantity", "Prazo de execução", "number", c.term_quantity.clone())}
                {select("ct-f-term_unit", "Unidade do prazo", s.term_units.clone(), c.term_unit.clone())}
                {input("ct-f-declared", "Valor informado (R$)", "text", br(&c.declared_value))}
                {select("ct-f-readjust_kind", "Reajuste", s.readjust_kinds.clone(), c.readjust_kind.clone())}
                <div class="field-group" hidden=move || !readjust()>
                    {input("ct-f-readjust_index", "Índice de reajuste", "text", c.readjust_index.clone())}
                    {input("ct-f-readjust_base", "Data-base do reajuste", "date", c.readjust_base_date.clone())}
                    {input("ct-f-readjust_months", "Periodicidade (meses)", "number", c.readjust_months.clone())}
                </div>
                {select("ct-f-calendar", "Política de calendário", s.calendar_policies.clone(), c.calendar_policy.clone())}
                {input("ct-f-retention", "Retenção contratual (%)", "text", br(&c.retention_percent))}
                {input("ct-f-retention_basis", "Base da retenção", "text", c.retention_basis.clone())}
                <div class="field-group" hidden=move || k1() != "maintenance">{input("ct-f-maintenance", "Limite de manutenção (R$)", "text", br(&c.maintenance_limit))}</div>
                <div class="field-group" hidden=move || k2() != "design">{input("ct-f-deliverables", "Entregáveis do projeto", "area", c.deliverables.clone())}</div>
                <div class="field-group" hidden=move || k3() != "consulting">
                    {input("ct-f-fee", "Remuneração percentual (%) (opcional)", "text", br(&c.fee_percent))}
                    {select("ct-f-fee_base", "Contrato base da remuneração", d.fee_bases.clone(), c.fee_base_contract_id.clone())}
                </div>
                {select("ct-f-document", "Instrumento assinado (documento da referência)", documents, c.document_id.clone())}
            </div>
            <div class="form-actions">{button("ct-f-save", "Gravar rascunho", true, save)}</div>
        </section>
    }
    .into_any()
}

fn cover_view(d: &ContractDetail) -> AnyView {
    let c = &d.cover;
    let party = d.counterparty.as_ref().map(|p| {
        let mut t = p.name.clone();
        if let Some(doc) = &p.document {
            t.push_str(&format!(" ({doc})"));
        }
        if let Some(e) = &p.email {
            t.push_str(&format!(", {e}"));
        }
        t
    });
    let rows = [
        ("Perspectiva", d.perspective_label.clone()),
        ("Tipo de contrato", d.kind_label.clone()),
        ("Regime", d.regime_label.clone()),
        ("Objeto", c.object.clone()),
        (
            "Outra parte",
            party.unwrap_or_else(|| "Não informada".into()),
        ),
        (
            "Vigência",
            if c.valid_from.is_empty() {
                String::new()
            } else {
                format!("{} a {}", day(&c.valid_from), day(&c.valid_to))
            },
        ),
        (
            "Execução",
            if d.execution_end.is_empty() {
                String::new()
            } else {
                format!(
                    "{} até {} ({})",
                    day(&c.execution_start),
                    d.execution_end,
                    d.term_days
                )
            },
        ),
        ("Instrumento", d.document_label.clone()),
        ("Formalização", d.formalized_label.clone()),
    ];
    view! {
        <dl class="summary-list">{rows.into_iter().filter(|(_, v)| !v.trim().is_empty()).map(|(l, v)| view! { <div><dt>{l}</dt><dd>{v}</dd></div> }).collect_view()}</dl>
    }
    .into_any()
}

fn works(d: &ContractDetail) -> AnyView {
    let k = k();
    let edit = d.can_edit;
    let rows = d
        .works
        .iter()
        .map(|w| {
            let id = w.id.clone();
            let remove = move |_| {
                let link_id = id.clone();
                k.act(
                    move |context, contract_id, expected_version| ContractCommand::RemoveWork {
                        context,
                        contract_id,
                        expected_version,
                        link_id,
                    },
                    "",
                )
            };
            view! { <tr><td>{w.work.clone()}</td><td>{w.budget.clone()}</td><td>{w.base_label.clone()}</td><td>{w.amount_label.clone()}</td>
                <td>{if w.current { "Atual" } else { "Deixou de valer" }}</td>
                <td><button type="button" class="secondary-button" hidden=!edit disabled=move || k.busy.get() on:click=remove>"Retirar"</button></td></tr> }
        })
        .collect_view();
    let options: Vec<Choice> = d
        .base_options
        .iter()
        .enumerate()
        .map(|(i, o)| Choice {
            value: i.to_string(),
            label: format!(
                "{}, {}: {} ({})",
                o.work,
                o.budget,
                o.label,
                money(&o.amount)
            ),
        })
        .collect();
    let bases = d.base_options.clone();
    let add = move || {
        let Some(o) = k
            .take("ct-w-base")
            .parse::<usize>()
            .ok()
            .and_then(|i| bases.get(i).cloned())
        else {
            k.local_error("Escolha a obra e a base do valor.", "ct-w-base");
            return;
        };
        k.act(
            move |context, contract_id, expected_version| ContractCommand::AddWork {
                context,
                contract_id,
                expected_version,
                work_id: o.work_id,
                budget_id: o.budget_id,
                base_kind: o.base_kind,
                base_id: o.base_id,
            },
            "ct-w-",
        )
    };
    let v = &d.values;
    view! {
        <section class="parties-part" aria-labelledby="ct-works-heading">
            <h3 id="ct-works-heading">"Obras e valor"</h3>
            <p>"O valor calculado é a soma dos serviços contratados: os itens copiados das bases ligadas (revisão de orçamento aprovada ou escolha de fornecedor aprovada) mais as incidências percentuais. O valor informado precisa ser igual; não há tolerância."</p>
            <div class="tc-table-wrap"><table class="tc-table"><caption class="visually-hidden">"Obras do contrato"</caption>
                <thead><tr><th scope="col">"Obra"</th><th scope="col">"Orçamento"</th><th scope="col">"Base"</th><th scope="col">"Valor da base"</th><th scope="col">"Situação da base"</th><th scope="col">"Ação"</th></tr></thead>
                <tbody>{rows}</tbody></table></div>
            <dl class="summary-list">
                <div><dt>"Valor informado"</dt><dd>{v.declared.clone()}</dd></div>
                <div><dt>"Valor calculado"</dt><dd>{v.calculated.clone()}</dd></div>
                <div><dt>"Diferença"</dt><dd>{v.difference.clone()}</dd></div>
            </dl>
            <div hidden=!edit class="form-grid">
                {select("ct-w-base", "Obra e base do valor", options, String::new())}
                <div class="form-actions">{button("ct-w-add", "Incluir obra", false, add)}</div>
            </div>
        </section>
    }
    .into_any()
}

fn managers(s: &ContractState, d: &ContractDetail) -> AnyView {
    let k = k();
    let can = d.can_add_manager;
    let remove_can = s.abilities.manager;
    let rows = d
        .managers
        .iter()
        .map(|m| {
            let since = if m.until.is_empty() { format!("Desde {}", m.since) } else { format!("{} a {}", m.since, m.until) };
            view! { <li>{m.label.clone()}", "{since}{if m.active { "" } else { " (inativo)" }}</li> }
        })
        .collect_view();
    let active: Vec<Choice> = d
        .managers
        .iter()
        .filter(|m| m.active)
        .map(|m| Choice {
            value: m.user_id.clone(),
            label: m.label.clone(),
        })
        .collect();
    let add = move || {
        let email = k.take("ct-m-email");
        k.act(
            move |context, contract_id, expected_version| ContractCommand::AddManager {
                context,
                contract_id,
                expected_version,
                email,
            },
            "ct-m-",
        )
    };
    let remove = move || {
        let (user_id, replacement, reason) = (
            k.take("ct-m-who"),
            k.take("ct-m-replacement"),
            k.take("ct-m-reason"),
        );
        k.act(
            move |context, contract_id, expected_version| ContractCommand::RemoveManager {
                context,
                contract_id,
                expected_version,
                user_id,
                replacement,
                reason,
            },
            "ct-m-",
        )
    };
    view! {
        <section class="parties-part" aria-labelledby="ct-managers-heading">
            <h3 id="ct-managers-heading">"Gestores"</h3>
            <p>"O contrato tem sempre ao menos um gestor ativo. Quem é indicado precisa ter Gerir contrato nesta referência."</p>
            <ul>{rows}</ul>
            <div hidden=!can class="form-grid">
                {input("ct-m-email", "E-mail de quem passa a gerir", "email", String::new())}
                <div class="form-actions">{button("ct-m-add", "Incluir gestor", false, add)}</div>
            </div>
            <div hidden=!remove_can class="form-grid">
                {select("ct-m-who", "Gestor que deixa a função", active, String::new())}
                {input("ct-m-replacement", "E-mail do substituto (se for o último)", "email", String::new())}
                {input("ct-m-reason", "Motivo", "text", String::new())}
                <div class="form-actions">{button("ct-m-remove", "Inativar gestor", false, remove)}</div>
            </div>
        </section>
    }
    .into_any()
}

fn status(d: &ContractDetail) -> AnyView {
    let k = k();
    let can = d.can_record_status;
    let pending = d.execution_status == "administrative_pending";
    let events = d
        .events
        .iter()
        .map(|e| {
            let kind = if e.correction { format!("Correção do evento {}", e.corrects.unwrap_or_default()) } else { "Evento".into() };
            view! { <tr><td>{e.sequence}</td><td>{kind}</td><td>{format!("{} para {}", e.from_label, e.to_label)}</td>
                <td>{e.effective_on.clone()}{if e.effective_now.is_empty() || e.effective_now == e.effective_on { String::new() } else { format!(" (corrigida para {})", e.effective_now) }}</td>
                <td>{e.justification.clone()}</td><td>{e.author.clone()}</td></tr> }
        })
        .collect_view();
    let choices: Vec<Choice> = d
        .events
        .iter()
        .filter(|e| e.correctable)
        .map(|e| Choice {
            value: e.id.clone(),
            label: format!(
                "Evento {}: {} para {}",
                e.sequence, e.from_label, e.to_label
            ),
        })
        .collect();
    let has_events = !choices.is_empty();
    let record = move || {
        let (effective_on, justification) = (k.take("ct-s-date"), k.take("ct-s-why"));
        let target = if pending {
            "resume"
        } else {
            "administrative_pending"
        }
        .to_owned();
        k.act(
            move |context, contract_id, expected_version| ContractCommand::RecordStatus {
                context,
                contract_id,
                expected_version,
                target,
                effective_on,
                justification,
            },
            "ct-s-",
        )
    };
    let correct = move || {
        let (event_id, effective_on, justification) = (
            k.take("ct-c-event"),
            k.take("ct-c-date"),
            k.take("ct-c-why"),
        );
        k.act(
            move |context, contract_id, expected_version| ContractCommand::CorrectStatus {
                context,
                contract_id,
                expected_version,
                event_id,
                effective_on,
                justification,
            },
            "ct-c-",
        )
    };
    view! {
        <section class="parties-part" aria-labelledby="ct-status-heading" hidden=d.state != "formalized">
            <h3 id="ct-status-heading">"Situação da execução"</h3>
            <p>{format!("Situação atual: {}. Ela só muda por evento com data e justificativa. O início vem da ordem de início autorizada; paralisação e retomada vêm das ordens próprias na seção Paralisação; a conclusão será registro próprio de etapa posterior.", d.execution_label)}</p>
            <div class="tc-table-wrap" hidden=!has_events><table class="tc-table"><caption class="visually-hidden">"Eventos de situação"</caption>
                <thead><tr><th scope="col">"Nº"</th><th scope="col">"Tipo"</th><th scope="col">"Mudança"</th><th scope="col">"Data eficaz"</th><th scope="col">"Justificativa"</th><th scope="col">"Registrado por"</th></tr></thead>
                <tbody>{events}</tbody></table></div>
            <div hidden=!can class="form-grid">
                {input("ct-s-date", "Data eficaz", "date", String::new())}
                {input("ct-s-why", "Justificativa", "area", String::new())}
                <div class="form-actions">{button("ct-s-save", if pending { "Encerrar pendência administrativa" } else { "Registrar pendência administrativa" }, false, record)}</div>
            </div>
            <div hidden=!(can && has_events) class="form-grid">
                <h4>"Corrigir evento"</h4>
                <p>"O evento original fica preservado; a correção exige segundo fator e entra no histórico."</p>
                {select("ct-c-event", "Evento a corrigir", choices, String::new())}
                {input("ct-c-date", "Data eficaz correta", "date", String::new())}
                {input("ct-c-why", "Justificativa da correção", "area", String::new())}
                <div class="form-actions">{button("ct-c-save", "Registrar correção", false, correct)}</div>
            </div>
        </section>
    }
    .into_any()
}

fn detail(s: &ContractState, d: &ContractDetail) -> AnyView {
    let k = k();
    let missing = d.missing.clone();
    let has_missing = !missing.is_empty() && d.can_edit;
    let submit = move || {
        k.act(
            |context, contract_id, expected_version| ContractCommand::Submit {
                context,
                contract_id,
                expected_version,
            },
            "",
        )
    };
    let formalize = move || {
        k.act(
            |context, contract_id, expected_version| ContractCommand::Formalize {
                context,
                contract_id,
                expected_version,
            },
            "",
        )
    };
    let back = move || {
        let reason = k.take("ct-a-reason");
        k.act(
            move |context, contract_id, expected_version| ContractCommand::Return {
                context,
                contract_id,
                expected_version,
                reason,
            },
            "ct-a-",
        )
    };
    let discard = move || {
        let reason = k.take("ct-a-reason");
        k.act(
            move |context, contract_id, expected_version| ContractCommand::Discard {
                context,
                contract_id,
                expected_version,
                reason,
            },
            "ct-a-",
        )
    };
    let needs_reason = d.can_return || d.can_discard;
    view! {
        <section class="parties-part" aria-labelledby="ct-detail-heading" data-contract-state=d.state.clone()>
            <h2 id="ct-detail-heading" tabindex="-1">{format!("Contrato {}", d.code)}</h2>
            <p class="status-line">{format!("{}. Situação: {}.", d.state_label, d.execution_label)}{if d.operable { " Pode ser usado nas próximas etapas." } else { " Ainda não autoriza execução, medição nem faturamento." }}</p>
            <p>{d.next_step.clone()}</p>
            <nav class="ct-jump" aria-label="Seções do contrato" hidden=!d.start_order.available><a href="#ordem-inicio">"Ir para a ordem de início"</a><a href="#paralisacao" hidden=!d.pause.available>"Ir para a paralisação"</a><a href="#medicoes" hidden=!d.measurement.available>"Ir para as medições"</a></nav>
            <p id="ct-base-warning" class="ct-warning" role="note" hidden=d.base_warning.is_empty()>{d.base_warning.clone()}</p>
            <p hidden=d.return_reason.is_empty()>{format!("Devolvido ao rascunho: {}", d.return_reason)}</p>
            <p hidden=d.discard_reason.is_empty()>{format!("Descartado: {}", d.discard_reason)}</p>
            <div class="permission-notice" hidden=!has_missing><h3>"O que falta para enviar"</h3>
                <ul>{missing.into_iter().map(|m| view! { <li>{m}</li> }).collect_view()}</ul></div>
            {if d.can_edit { cover_form(s, d) } else { cover_view(d) }}
            {works(d)}
            {services::services(d)}
            {stages::stages(d)}
            {schedule::schedule(d)}
            {start_order::start_order(d)}
            {pause::pause(d)}
            {measurement::measurement(d)}
            <section class="parties-part" aria-labelledby="ct-acts-heading" hidden=!(d.can_submit || d.can_formalize || needs_reason || !d.formalize_blocker.is_empty())>
                <h3 id="ct-acts-heading">"Envio e formalização"</h3>
                <p hidden=d.formalize_blocker.is_empty()>{d.formalize_blocker.clone()}</p>
                <div class="form-actions">
                    <span hidden=!d.can_submit>{button("ct-a-submit", "Enviar para formalização", true, submit)}</span>
                    <span hidden=!d.can_formalize>{button("ct-a-formalize", "Formalizar contrato", true, formalize)}</span>
                </div>
                <p hidden=!d.can_formalize>"A formalização interna registra que o instrumento assinado foi conferido; não equivale a assinatura qualificada."</p>
                <div hidden=!needs_reason class="form-grid">
                    {input("ct-a-reason", "Motivo (para devolver ou descartar)", "text", String::new())}
                    <div class="form-actions">
                        <span hidden=!d.can_return>{button("ct-a-return", "Devolver ao rascunho", false, back)}</span>
                        <span hidden=!d.can_discard>{button("ct-a-discard", "Descartar rascunho", false, discard)}</span>
                    </div>
                </div>
            </section>
            {managers(s, d)}
            {status(d)}
        </section>
    }
    .into_any()
}

fn body() -> AnyView {
    let k = k();
    view! {
        {move || k.state.with(|s| s.as_ref().map(|s| view! { {create(s)}{list(s)} }.into_any()))}
        {move || k.state.with(|s| s.as_ref().and_then(|s| s.detail.as_ref().map(|d| detail(s, d))))}
    }
    .into_any()
}

#[component]
pub fn ContractsPage() -> impl IntoView {
    let k = K {
        state: RwSignal::new(None),
        csrf: RwSignal::new(String::new()),
        ready: RwSignal::new(false),
        busy: RwSignal::new(false),
        error: RwSignal::new(None),
        message: RwSignal::new(String::new()),
        vals: RwSignal::new(BTreeMap::new()),
        selected: RwSignal::new(String::new()),
        key: StoredValue::new(None),
    };
    provide_context(k);
    let query = leptos_router::hooks::use_query_map();
    if let Some(id) = query.with_untracked(|m| m.get("contrato"))
        && id.len() == 36
    {
        k.selected.set(id);
    }
    Effect::new(move |_| k.load());
    let company = move || {
        k.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    view! {
        <Title text="Contratos | Canteiro 360"/>
        <section class="prototype-shell parties-page contracts-page" aria-labelledby="ct-heading"
            data-contract-ready=move || k.ready.get().to_string()
            data-contract-busy=move || k.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Contratos privados"</p><h1 id="ct-heading">"Contratos"</h1>
                <p>"Registre partes, regime, vigência, prazo e valor do contrato. O contrato é ato próprio: a escolha de fornecedor ou o orçamento aprovado não o formalizam sozinhos."</p></div>
            </div>
            <div id="ct-feedback" tabindex="-1"
                class=move || if k.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if k.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true"
                hidden=move || k.error.get().is_none() && k.message.get().is_empty()>
                <p>{move || k.error.get().map(|e| e.message).unwrap_or_else(|| k.message.get())}</p>
            </div>
            <div class="parties-part" hidden=move || k.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para usar os contratos. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(k.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"Os contratos pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(k.ready.get() && company())>{body()}</div>
        </section>
    }
}
