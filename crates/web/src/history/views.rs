use super::{
    instant,
    model::{History, field},
};
use canteiro_contracts::history::*;
use canteiro_domain::concurrency::ComparisonState;
use leptos::prelude::*;

fn history() -> History {
    expect_context::<History>()
}

fn state_label(state: ComparisonState) -> &'static str {
    match state {
        ComparisonState::Unchanged => "Sem alteração",
        ComparisonState::SavedOnly => "Alterado por outra pessoa; seu rascunho não mexeu",
        ComparisonState::DraftOnly => "Alterado somente no seu rascunho",
        ComparisonState::Converged => "As duas versões chegaram ao mesmo valor",
        ComparisonState::Conflict => "Valores diferentes: escolha qual manter",
    }
}

#[component]
pub(super) fn RecordPanel() -> impl IntoView {
    let h = history();
    let record = move || h.state.get().and_then(|s| s.record);
    let allocation = move || h.state.get().and_then(|s| s.allocation);
    let other_editing = move || allocation().is_some_and(|a| !a.mine);
    // Autor e horário da versão só aparecem para quem vê o histórico completo.
    let full = move || h.state.get().is_some_and(|s| s.full_history);
    view! {
        <section class="history-card" aria-labelledby="history-record-title">
            <h2 id="history-record-title">"Cadastro da empresa"</h2>
            <dl class="history-values">
                <div><dt>"Nome salvo"</dt><dd id="history-saved-name">{move || record().map(|r| field(&r, "name").to_owned()).unwrap_or_default()}</dd></div>
                <div><dt>"Versão"</dt><dd id="history-version">{move || record().map(|r| r.version.to_string()).unwrap_or_default()}</dd></div>
                <div hidden=move || !full()><dt>"Salva por"</dt><dd>{move || record().and_then(|r| r.saved_by).unwrap_or_else(|| "Registro anterior".into())}</dd></div>
                <div hidden=move || !full()><dt>"Em"</dt><dd>{move || record().and_then(|r| r.saved_at).map(|v| instant(&v)).unwrap_or_else(|| "Não informado".into())}</dd></div>
            </dl>
            <p id="history-allocation" class="history-note" hidden=move || allocation().is_none()>
                {move || allocation().map(|a| if a.mine {
                    format!("Você está editando este cadastro. A reserva vale até {} e é renovada enquanto esta página estiver aberta.", instant(&a.expires_at))
                } else {
                    format!("{} está editando este cadastro até {}. Você pode consultar, mas não salvar, até a edição terminar.", a.holder_email, instant(&a.expires_at))
                }).unwrap_or_default()}
            </p>
            <p class="history-note" hidden=move || h.state.get().is_none_or(|s| s.can_edit)>
                "Somente administradores com verificação em duas etapas alteram o cadastro. Você pode consultar o histórico autorizado abaixo."
            </p>
            <div class="form-actions" hidden=move || h.editing.get() || h.state.get().is_none_or(|s| !s.can_edit)>
                <button id="history-edit" type="button" class="primary-button"
                    disabled=move || h.busy.get() || other_editing()
                    on:click=move |_| h.start_edit()>"Editar cadastro"</button>
            </div>
        </section>
    }
}

#[component]
pub(super) fn EditPanel() -> impl IntoView {
    let h = history();
    let base_version = move || h.base.get().map(|b| b.version).unwrap_or_default();
    view! {
        <section class="history-card history-edit" aria-labelledby="history-edit-title">
            <h2 id="history-edit-title">"Alterar o cadastro"</h2>
            <p id="history-draft-base">{move || format!("Seu rascunho parte da versão {}. Ele fica somente nesta aba até você salvar.", base_version())}</p>
            <div class="history-lost" hidden=move || h.lease.get().is_some()>
                <p>"Sua reserva de edição terminou ou foi assumida por outra pessoa. O rascunho continua aqui. Reabra a edição para conferir a versão atual antes de salvar."</p>
                <button id="history-reopen" type="button" class="secondary-button" disabled=move || h.busy.get() on:click=move |_| h.start_edit()>"Reabrir edição"</button>
            </div>
            <form method="post" action="/historico" novalidate=true on:submit=move |event| { event.prevent_default(); h.save(); }>
                <div class="field">
                    <label for="history-name">"Nome da empresa"</label>
                    <input id="history-name" type="text" maxlength="160" autocomplete="organization" required=true
                        disabled=move || h.busy.get()
                        prop:value=move || h.draft_name.get()
                        on:input=move |e| h.draft_name.set(event_target_value(&e))/>
                </div>
                <div class="field">
                    <label for="history-reason">"Motivo da alteração"</label>
                    <textarea id="history-reason" maxlength="500" rows="3" required=true aria-describedby="history-reason-hint"
                        disabled=move || h.busy.get()
                        prop:value=move || h.reason.get()
                        on:input=move |e| h.reason.set(event_target_value(&e))></textarea>
                    <p id="history-reason-hint" class="field-hint">"O motivo aparece no histórico da empresa, com seu nome e a versão gerada."</p>
                </div>
                <div class="form-actions">
                    <button id="history-save" type="submit" class="primary-button" disabled=move || h.busy.get()>"Salvar alteração"</button>
                    <button id="history-cancel" type="button" class="secondary-button" disabled=move || h.busy.get() on:click=move |_| h.cancel()>"Encerrar sem salvar"</button>
                </div>
            </form>
        </section>
    }
}

#[component]
pub(super) fn ConflictPanel() -> impl IntoView {
    let h = history();
    let saved = move || h.conflict.get();
    view! {
        <section id="history-conflict" class="history-card history-conflict" aria-labelledby="history-conflict-title">
            <h2 id="history-conflict-title" tabindex="-1">"Outra versão foi salva antes da sua"</h2>
            <p id="history-conflict-summary">{move || saved().map(|s| format!(
                "A versão {} foi salva por {} em {}. Nada do seu rascunho foi gravado. Compare e escolha como continuar.",
                s.version,
                s.saved_by.unwrap_or_else(|| "outra pessoa".into()),
                s.saved_at.map(|v| instant(&v)).unwrap_or_else(|| "data não informada".into()),
            )).unwrap_or_default()}</p>
            <div class="history-table-wrap" role="region" aria-labelledby="history-conflict-title" tabindex="0">
                <table class="history-table">
                    <caption class="visually-hidden">"Comparação entre a versão aberta, a versão salva e o rascunho"</caption>
                    <thead><tr>
                        <th scope="col">"Campo"</th>
                        <th scope="col">{move || format!("Você abriu (versão {})", h.base.get().map(|b| b.version).unwrap_or_default())}</th>
                        <th scope="col">{move || format!("Salvo agora (versão {})", saved().map(|s| s.version).unwrap_or_default())}</th>
                        <th scope="col">"Seu rascunho"</th>
                        <th scope="col">"Situação"</th>
                    </tr></thead>
                    <tbody>
                        <For each=move || h.comparison() key=|c| (c.key.clone(), c.saved.clone(), c.draft.clone()) let:c>
                            <tr data-state=format!("{:?}", c.state).to_lowercase()>
                                <th scope="row">{c.label.clone()}</th>
                                <td data-label="Você abriu">{c.base.clone()}</td>
                                <td data-label="Salvo agora" class="history-saved">{c.saved.clone()}</td>
                                <td data-label="Seu rascunho">{c.draft.clone()}</td>
                                <td data-label="Situação">{state_label(c.state)}</td>
                            </tr>
                        </For>
                    </tbody>
                </table>
            </div>
            <div class="form-actions">
                <button id="history-keep" type="button" class="primary-button" on:click=move |_| h.keep_draft()>{move || format!("Manter meu rascunho sobre a versão {}", saved().map(|s| s.version).unwrap_or_default())}</button>
                <button id="history-use-saved" type="button" class="secondary-button" on:click=move |_| h.use_saved()>"Usar a versão salva"</button>
            </div>
        </section>
    }
}

fn version_text(event: &AuditEventView) -> String {
    match (event.previous_version, event.version) {
        (Some(before), Some(after)) => format!("Versão {before} para {after}"),
        (None, Some(after)) => format!("Versão {after}"),
        _ => String::new(),
    }
}

#[component]
fn EventItem(event: AuditEventView) -> impl IntoView {
    let versions = version_text(&event);
    let has_versions = !versions.is_empty();
    let late = event.late.then(|| {
        format!(
            "Fato ocorrido em {}, registrado depois.",
            instant(&event.occurred_at)
        )
    });
    let reason = (!event.reason.is_empty()).then(|| event.reason.clone());
    view! {
        <li class="history-event" data-sequence=event.sequence>
            <p class="history-event-head"><span class="history-sequence">{format!("Nº {}", event.sequence)}</span>
                <strong>{event.action_label.clone()}</strong></p>
            <p class="history-meta">{format!("{} · {} · {}", instant(&event.recorded_at), event.author, event.entity_label)}</p>
            <Show when=move || has_versions><p class="history-meta">{versions.clone()}</p></Show>
            {late.map(|text| view! { <p class="history-late">{text}</p> })}
            {reason.map(|text| view! { <p class="history-reason"><strong>"Motivo: "</strong>{text}</p> })}
            <ul class="history-changes">
                {event.changes.into_iter().map(|c| view! {
                    <li><strong>{c.label}</strong>": "
                        {if c.before.is_empty() { c.after } else { format!("{} para {}", c.before, c.after) }}</li>
                }).collect_view()}
            </ul>
            <p class="history-hash">{format!("Encadeamento {}", event.hash_prefix)}</p>
        </li>
    }
}

#[component]
pub(super) fn ReportPanel() -> impl IntoView {
    let h = history();
    let state = move || h.state.get();
    let export = move || {
        state()
            .and_then(|s| {
                s.organization.map(|o| {
                    format!(
                        "/api/history/report.tsv?organization_id={}&context_version={}",
                        o.id, s.context_version
                    )
                })
            })
            .unwrap_or_default()
    };
    let range = move || {
        state()
            .map(|s| {
                if s.total_events == 0 {
                    if s.full_history {
                        "Nenhum evento registrado.".to_owned()
                    } else {
                        "Nenhum evento das obras, contratos e orçamentos que você pode consultar."
                            .to_owned()
                    }
                } else {
                    format!(
                        "Eventos {} a {} de {}, do mais antigo para o mais recente.",
                        s.offset + 1,
                        s.offset + s.events.len() as i64,
                        s.total_events
                    )
                }
            })
            .unwrap_or_default()
    };
    view! {
        <section class="history-card" aria-labelledby="history-report-title">
            <h2 id="history-report-title">"Histórico da empresa"</h2>
            <p>{move || if state().is_some_and(|s| s.full_history) {
                "Todos os atos registrados nesta empresa, em ordem cronológica. Nenhum registro pode ser alterado ou removido."
            } else {
                "Atos das obras, contratos e orçamentos que você pode consultar, em ordem cronológica."
            }}</p>
            <p id="history-chain" class="history-chain" hidden=move || state().and_then(|s| s.chain).is_none()
                data-intact=move || state().and_then(|s| s.chain).is_some_and(|c| c.intact).to_string()>
                {move || state().and_then(|s| s.chain).map(|c| if c.intact {
                    format!("Encadeamento conferido: {} registros íntegros, sem lacunas.", c.checked)
                } else {
                    format!("Atenção: o encadeamento não confere a partir do registro {}. Acione o suporte e preserve este relatório.", c.first_break.unwrap_or(c.checked + 1))
                })}
            </p>
            <p id="history-chain-pending" class="history-chain" hidden=move || !state().is_some_and(|s| s.full_history && s.chain.is_none())>
                "O encadeamento confere que nenhum registro foi alterado, removido ou incluído fora de ordem. A conferência percorre todo o histórico e é feita quando você pedir."
                " "
                <button id="history-verify" type="button" class="secondary-button"
                    disabled=move || h.busy.get()
                    on:click=move |_| h.verify_chain()>"Conferir encadeamento"</button>
            </p>
            <div class="history-toolbar">
                <p id="history-range" role="status">{range}</p>
                <button id="history-previous" type="button" class="secondary-button"
                    disabled=move || h.busy.get() || state().is_none_or(|s| s.offset == 0)
                    on:click=move |_| { if let Some(s) = state() { h.load(Some((s.offset - 50).max(0)), false); } }>"Anteriores"</button>
                <button id="history-next" type="button" class="secondary-button"
                    disabled=move || h.busy.get() || state().is_none_or(|s| s.offset + (s.events.len() as i64) >= s.total_events)
                    on:click=move |_| { if let Some(s) = state() { h.load(Some(s.offset + 50), false); } }>"Mais recentes"</button>
                <a id="history-export" class="text-link" href=export download="historico.tsv">"Exportar relatório (planilha)"</a>
            </div>
            <ol id="history-events" class="history-events">
                <For each=move || state().map(|s| s.events).unwrap_or_default() key=|e| e.sequence let:event>
                    <EventItem event=event/>
                </For>
            </ol>
        </section>
    }
}

#[component]
pub(super) fn CommunicationsPanel() -> impl IntoView {
    let h = history();
    view! {
        <section class="history-card" aria-labelledby="history-communications-title">
            <h2 id="history-communications-title">"Comunicações à equipe"</h2>
            <p>"Avisos gerados pelos atos acima. Eles são enviados depois que o ato é gravado; uma falha no envio não desfaz o ato e não gera aviso repetido."</p>
            <p hidden=move || h.state.get().is_some_and(|s| !s.communications.is_empty())>"Nenhuma comunicação registrada."</p>
            <ul id="history-communications" class="history-list">
                <For each=move || h.state.get().map(|s| s.communications).unwrap_or_default() key=|c| (c.id.clone(), c.version) let:c>
                    <li data-status=c.status.clone()>
                        <p><strong>{c.topic.clone()}</strong></p>
                        <p class="history-meta">{format!("{} · {} tentativa(s) · criado em {}", c.status_label, c.attempts, instant(&c.created_at))}</p>
                        {c.error_label.clone().map(|e| view! { <p class="history-late">{e}</p> })}
                        {c.retry_hint.clone().map(|t| view! { <p class="history-meta history-retry-hint">{t}</p> })}
                        {c.retry.then(|| {
                            let id = c.id.clone();
                            let version = c.version;
                            view! { <button type="button" class="secondary-button history-retry" disabled=move || h.busy.get()
                                on:click=move |_| h.retry(id.clone(), version)>"Enviar novamente"</button> }
                        })}
                    </li>
                </For>
            </ul>
        </section>
    }
}

#[component]
pub(super) fn NoticesPanel() -> impl IntoView {
    let h = history();
    view! {
        <section class="history-card" aria-labelledby="history-notices-title">
            <h2 id="history-notices-title">"Seus avisos nesta empresa"</h2>
            <p hidden=move || h.state.get().is_some_and(|s| !s.notices.is_empty())>"Você não tem avisos nesta empresa."</p>
            <ul id="history-notices" class="history-list">
                <For each=move || h.state.get().map(|s| s.notices).unwrap_or_default() key=|n| (n.created_at.clone(), n.title.clone()) let:n>
                    <li><p><strong>{n.title.clone()}</strong></p><p>{n.body.clone()}</p><p class="history-meta">{instant(&n.created_at)}</p></li>
                </For>
            </ul>
        </section>
    }
}
