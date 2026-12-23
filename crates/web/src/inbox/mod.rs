//! Caixa de pendências e avisos (issue 15). A lista vem ordenada por prazo e impacto do
//! servidor. Nenhum botão desta tela aprova, decide ou paga: o ato é feito na tela do
//! módulo, que confere tudo de novo. Abrir o link de um item só lê.
mod model;

use canteiro_contracts::inbox::{InboxItemView, PreferenceView};
use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;
use model::Inbox;

fn inbox() -> Inbox {
    expect_context::<Inbox>()
}

#[component]
pub fn InboxPage() -> impl IntoView {
    let b = Inbox::new();
    provide_context(b);
    let params = use_params_map();
    Effect::new(move |_| {
        let linked = params.with(|p| match (p.get("organization"), p.get("item")) {
            (Some(o), Some(i)) => Some((o, i)),
            _ => None,
        });
        b.linked.set(linked);
        b.focused.set(None);
        b.focus_error.set(None);
        b.load(false);
    });
    let company = move || {
        b.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    let counts = move || {
        b.state
            .with(|s| {
                s.as_ref().map(|s| {
                    let c = &s.counts;
                    let n = |v: u32, one: &str, many: &str| {
                        format!("{v} {}", if v == 1 { one } else { many })
                    };
                    format!(
                        "{}, {}, {}. Hoje: {}.",
                        n(c.open, "aberta", "abertas"),
                        n(c.overdue, "vencida", "vencidas"),
                        n(
                            c.muted,
                            "com lembretes silenciados",
                            "com lembretes silenciados"
                        ),
                        s.today
                    )
                })
            })
            .unwrap_or_default()
    };
    let empty = move || {
        b.state
            .with(|s| s.as_ref().is_some_and(|s| s.groups.is_empty()))
    };
    view! {
        <Title text="Pendências | Canteiro 360"/>
        <section class="prototype-shell history-page inbox-page" aria-labelledby="inbox-heading"
            data-inbox-ready=move || b.ready.get().to_string()
            data-inbox-busy=move || b.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Prazos, aprovações e tarefas"</p><h1 id="inbox-heading">"Pendências"</h1>
                    <p>"O que depende de você nesta empresa, com o que vence primeiro no topo. Cada item diz por que é seu e onde resolver. Esta caixa não aprova nem decide nada: o ato é feito na tela de origem, com as conferências de sempre."</p></div>
                <a class="text-link" href="/historico">"Histórico"</a>
            </div>
            <div id="inbox-feedback" tabindex="-1"
                class=move || if b.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if b.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true"
                hidden=move || b.error.get().is_none() && b.message.get().is_empty()>
                <p>{move || b.error.get().map(|e| e.message).unwrap_or_else(|| b.message.get())}</p>
            </div>
            <div class="parties-part" hidden=move || b.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para consultar suas pendências. Nada é alterado ao abrir esta página."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(b.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"As pendências pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(b.ready.get() && company())>
                {linked_panel()}
                {forward_panel()}
                <div class="history-toolbar">
                    <p id="inbox-counts">{counts}</p>
                    <button type="button" id="inbox-refresh" class="secondary-button"
                        disabled=move || b.busy.get() on:click=move |_| b.load(true)>"Atualizar"</button>
                </div>
                <div class="history-card" hidden=move || !empty()>
                    <h2>"Nenhuma pendência aberta"</h2>
                    <p>"Quando um prazo, uma aprovação ou uma tarefa depender de você, ela aparece aqui e na tela de origem."</p>
                </div>
                {move || b.state.with(|s| s.as_ref().map(|s| s.groups.clone()).unwrap_or_default()).into_iter().map(|group| {
                    let heading = format!("inbox-group-{}", slug(&group.title));
                    let labelled = heading.clone();
                    view! {
                        <section class="history-card inbox-group" aria-labelledby=labelled>
                            <h2 id=heading>{format!("{} ({})", group.title, group.items.len())}</h2>
                            <ul class="history-list inbox-list">
                                {group.items.into_iter().map(|item| item_card(item, false)).collect_view()}
                            </ul>
                        </section>
                    }
                }).collect_view()}
                {preferences()}
                {closed()}
            </div>
        </section>
    }
    .into_any()
}

fn slug(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
        .collect::<String>()
        .to_lowercase()
        .replace(' ', "-")
}

fn linked_panel() -> AnyView {
    let b = inbox();
    view! {
        <div hidden=move || b.linked.get().is_none()>
            <section class="history-card inbox-linked" aria-labelledby="inbox-linked-heading"
                hidden=move || b.focused.get().is_none()>
                <h2 id="inbox-linked-heading">"Pendência aberta pelo link"</h2>
                <ul class="history-list inbox-list">
                    {move || b.focused.get().map(|item| item_card(item, true))}
                </ul>
            </section>
            <section id="inbox-linked-missing" class="history-card history-conflict" role="alert"
                hidden=move || b.focus_error.get().is_none()>
                <h2>"Este link não está disponível"</h2>
                <p>{move || b.focus_error.get().map(|e| e.message).unwrap_or_default()}</p>
                <p>"Suas outras pendências continuam abaixo. Se esperava ver este item, confira se a empresa ativa é a certa."</p>
                <a class="text-link" href="/organizacoes">"Escolher empresa"</a>
            </section>
        </div>
    }
    .into_any()
}

fn item_card(item: InboxItemView, linked: bool) -> AnyView {
    let b = inbox();
    let prefix = if linked { "inbox-linked" } else { "inbox-item" };
    let id = item.id.clone();
    let version = item.version;
    let open = item.status == "open";
    let essential = item.essential;
    let can_forward = item.can_forward && !item.forward_candidates.is_empty();
    let forward_hint = (item.can_forward && item.forward_candidates.is_empty()).then_some(
        "Ninguém mais pode resolver este item agora. Para encaminhar, um administrador precisa dar a outra pessoa a permissão necessária.",
    );
    let for_forward = item.clone();
    let (mute_id, dismiss_id) = (id.clone(), id.clone());
    let muted = item.muted;
    view! {
        <li class="inbox-item" id=format!("{prefix}-{id}") data-inbox-item=id.clone()
            data-category=item.category.clone() data-status=item.status.clone()
            data-essential=essential.to_string()>
            <div class="history-event-head">
                <h3>{item.title.clone()}</h3>
                <span class="history-sequence">{item.category_label.clone()}</span>
                <span class="history-sequence">{item.impact_label.clone()}</span>
                {essential.then(|| view! { <span class="history-sequence inbox-essential">"Essencial"</span> })}
            </div>
            <p>{item.context.clone()}</p>
            <p class="inbox-due">{item.due_text.clone()}</p>
            <p class="history-meta">{item.reason.clone()}</p>
            <p class="history-meta">{format!("Situação: {}.", item.status_label)}</p>
            {item.occurrences_text.clone().map(|t| view! { <p class="history-meta">{t}</p> })}
            {item.forwarded_text.clone().map(|t| view! { <p class="history-note">{t}</p> })}
            <p class="history-meta">{item.recorded_text.clone()}</p>
            <p class="history-meta inbox-communication" data-state=item.communication_state.clone()>{item.communication_text.clone()}</p>
            <div class="form-actions inbox-actions" hidden=!open>
                {item.destination.clone().map(|href| view! { <a class="primary-button" data-act="open" href=href>{item.destination_label.clone()}</a> })}
                {(!linked).then(|| view! { <a class="text-link" data-act="link" href=item.link.clone()>"Link desta pendência"</a> })}
                {can_forward.then(|| view! {
                    <button type="button" class="secondary-button" data-act="forward" disabled=move || b.busy.get()
                        on:click=move |_| b.start_forward(&for_forward)>"Encaminhar"</button>
                })}
                {item.can_mute.then(|| view! {
                    <button type="button" class="secondary-button" data-act=if muted { "unmute" } else { "mute" }
                        disabled=move || b.busy.get()
                        on:click=move |_| b.mute(mute_id.clone(), version, !muted)>
                        {if muted { "Reativar lembretes" } else { "Silenciar lembretes" }}</button>
                })}
                {item.can_dismiss.then(|| view! {
                    <button type="button" class="secondary-button" data-act="dismiss" disabled=move || b.busy.get()
                        on:click=move |_| b.dismiss(dismiss_id.clone(), version)>"Marcar como lido"</button>
                })}
            </div>
            {(!item.mute_note.is_empty() && open).then(|| view! { <p class="field-hint">{item.mute_note.clone()}</p> })}
            {(open).then_some(forward_hint).flatten().map(|t| view! { <p class="field-hint">{t}</p> })}
        </li>
    }
    .into_any()
}

fn forward_panel() -> AnyView {
    let b = inbox();
    let options = move || {
        b.forwarding
            .get()
            .map(|f| f.candidates)
            .unwrap_or_default()
            .into_iter()
            .map(|(value, label)| view! { <option value=value>{label}</option> })
            .collect_view()
    };
    view! {
        <section class="history-card history-edit inbox-forward" aria-labelledby="inbox-forward-heading"
            hidden=move || b.forwarding.get().is_none()>
            <h2 id="inbox-forward-heading" tabindex="-1">{move || b.forwarding.get().map(|f| format!("Encaminhar: {}", f.title)).unwrap_or_default()}</h2>
            <p class="history-note">"Encaminhar não transfere autoridade. Só aparecem pessoas que já têm a permissão necessária nesta referência e não estão ligadas a quem pediu. O item sai da sua caixa e entra na caixa da pessoa escolhida."</p>
            <form novalidate=true on:submit=move |event| { event.prevent_default(); b.forward(); }>
                <div class="field">
                    <label for="inbox-forward-to">"Pessoa"</label>
                    <select id="inbox-forward-to" required=true
                        prop:value=move || b.forward_to.get()
                        on:change=move |event| b.forward_to.set(event_target_value(&event))>
                        <option value="">"Escolha"</option>
                        {options}
                    </select>
                </div>
                <div class="field">
                    <label for="inbox-forward-note">"Recado (opcional)"</label>
                    <textarea id="inbox-forward-note" maxlength="500"
                        prop:value=move || b.forward_note.get()
                        on:input=move |event| b.forward_note.set(event_target_value(&event))></textarea>
                    <p class="field-hint">"A pessoa vê o recado na caixa dela. Não inclua senha nem dado pessoal desnecessário."</p>
                </div>
                <div class="form-actions">
                    <button type="submit" id="inbox-forward-submit" class="primary-button" disabled=move || b.busy.get()>"Encaminhar"</button>
                    <button type="button" class="secondary-button" on:click=move |_| b.forwarding.set(None)>"Cancelar"</button>
                </div>
            </form>
        </section>
    }
    .into_any()
}

fn preferences() -> AnyView {
    let b = inbox();
    let list = move || {
        b.state
            .with(|s| {
                s.as_ref()
                    .map(|s| s.preferences.clone())
                    .unwrap_or_default()
            })
            .into_iter()
            // Aprovações são sempre essenciais: a opção não teria efeito.
            .filter(|p| p.category != "approval")
            .map(preference)
            .collect_view()
    };
    view! {
        <section class="history-card" aria-labelledby="inbox-preferences-heading">
            <h2 id="inbox-preferences-heading">"Avisos não essenciais"</h2>
            <p>"Silenciar uma categoria interrompe os avisos e lembretes dos itens não essenciais dela. Os itens continuam na caixa. Aprovações e prazos que bloqueiam uma etapa sempre geram aviso, por isso aprovações não aparecem aqui."</p>
            <ul class="history-list">{list}</ul>
        </section>
    }
    .into_any()
}

fn preference(p: PreferenceView) -> AnyView {
    let b = inbox();
    let id = format!("inbox-quiet-{}", p.category);
    let target = id.clone();
    let (category, quiet, version) = (p.category.clone(), p.quiet, p.version);
    view! {
        <li>
            <label for=target class="inbox-preference">
                <input type="checkbox" id=id prop:checked=quiet disabled=move || b.busy.get()
                    on:change=move |_| b.set_quiet(category.clone(), !quiet, version)/>
                {format!("Silenciar avisos não essenciais de {}", p.label.to_lowercase())}
            </label>
            <p class="field-hint">{p.note}</p>
        </li>
    }
    .into_any()
}

fn closed() -> AnyView {
    let b = inbox();
    let items = move || {
        b.state
            .with(|s| s.as_ref().map(|s| s.closed.clone()).unwrap_or_default())
    };
    view! {
        <details class="history-card inbox-closed" hidden=move || items().is_empty()>
            <summary>{move || format!("Encerradas recentemente ({})", items().len())}</summary>
            <ul class="history-list">
                {move || items().into_iter().map(|i| view! {
                    <li data-inbox-closed=i.id.clone()>
                        <p><strong>{i.title}</strong>{format!(" · {}", i.status_label)}</p>
                        <p class="history-meta">{i.context}</p>
                        <p class="history-meta">{i.communication_text}</p>
                    </li>
                }).collect_view()}
            </ul>
        </details>
    }
    .into_any()
}
