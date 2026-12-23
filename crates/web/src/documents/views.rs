use super::model::{Documents, FILE_INPUT};
use canteiro_contracts::documents::*;
use leptos::prelude::*;

fn documents() -> Documents {
    expect_context::<Documents>()
}

#[component]
pub(super) fn ScopePanel() -> impl IntoView {
    let d = documents();
    let scopes = move || d.state.get().map(|s| s.scopes).unwrap_or_default();
    view! {
        <section class="documents-card" aria-labelledby="documents-scope-title">
            <h2 id="documents-scope-title">"Obra, contrato ou orçamento"</h2>
            <Show when=move || scopes().is_empty()>
                <p>"Sua conta ainda não pode consultar documentos de nenhuma obra, contrato ou orçamento desta empresa. Peça o acesso ao administrador."</p>
            </Show>
            <Show when=move || !scopes().is_empty()>
                <div class="field">
                    <label for="documents-scope">"Referência"</label>
                    <select id="documents-scope" disabled=move || d.busy.get() prop:value=move || d.scope.get()
                        on:change=move |e| d.choose_scope(event_target_value(&e))>
                        <For each=scopes key=|s| s.id.clone() children=move |s| view! { <option value=s.id>{s.label}</option> }/>
                    </select>
                    <p class="field-hint">{move || if d.can_attach() {
                        "Você pode consultar e anexar documentos nesta referência."
                    } else {
                        "Você pode consultar os documentos desta referência. Para anexar, peça o ato Anexar documentos."
                    }}</p>
                </div>
            </Show>
            <p class="documents-warning" hidden=move || d.state.get().is_none_or(|s| s.storage_ready)>
                "O armazenamento de arquivos não está disponível neste servidor. A lista pode ser consultada, mas envios e downloads estão suspensos."
            </p>
        </section>
    }
}

#[component]
pub(super) fn UploadPanel() -> impl IntoView {
    let d = documents();
    let limits = move || d.state.get().map(|s| s.limits_text).unwrap_or_default();
    let categories = move || d.state.get().map(|s| s.categories).unwrap_or_default();
    let target = move || d.target.get();
    view! {
        <Show when=move || d.can_attach()>
            <section class="documents-card documents-upload" aria-labelledby="documents-upload-title">
                <h2 id="documents-upload-title">{move || match target() {
                    Some(t) => format!("Nova versão de {}", t.title),
                    None => "Anexar novo documento".to_owned(),
                }}</h2>
                <p id="documents-limits" class="field-hint">{limits}</p>
                <p class="history-note" hidden=move || target().is_none()>{move || target().map(|t| format!(
                    "A versão {} continuará guardada. O arquivo novo vira a versão {} depois da verificação de segurança.",
                    t.current_number, t.current_number + 1)).unwrap_or_default()}</p>
                <form method="post" action="/documentos" novalidate=true on:submit=move |e| { e.prevent_default(); d.upload(); }>
                    <Show when=move || target().is_none()>
                        <div class="documents-grid">
                            <div class="field">
                                <label for="documents-title">"Título do documento"</label>
                                <input id="documents-title" type="text" maxlength="160" required=true disabled=move || d.busy.get()
                                    prop:value=move || d.title.get() on:input=move |e| d.title.set(event_target_value(&e))/>
                            </div>
                            <div class="field">
                                <label for="documents-category">"Categoria"</label>
                                <select id="documents-category" disabled=move || d.busy.get() prop:value=move || d.category.get()
                                    on:change=move |e| d.category.set(event_target_value(&e))>
                                    <For each=categories key=|c| c.value.clone() children=move |c| view! { <option value=c.value>{c.label}</option> }/>
                                </select>
                            </div>
                        </div>
                    </Show>
                    <div class="field">
                        <label for="documents-description">"Descrição desta versão"</label>
                        <textarea id="documents-description" rows="2" maxlength="500" required=true disabled=move || d.busy.get()
                            aria-describedby="documents-description-hint"
                            prop:value=move || d.description.get() on:input=move |e| d.description.set(event_target_value(&e))></textarea>
                        <p id="documents-description-hint" class="field-hint">"Diga o que o arquivo contém ou o que mudou. A descrição fica registrada na versão."</p>
                    </div>
                    <div class="field">
                        <label for=FILE_INPUT>"Arquivo"</label>
                        <input id=FILE_INPUT type="file" accept=".pdf,.png,.jpg,.jpeg,application/pdf,image/png,image/jpeg" required=true
                            aria-describedby="documents-limits" disabled=move || d.busy.get()
                            on:change=move |e| { d.file_label.set(event_target_value(&e)); d.pending.set(None); }/>
                    </div>
                    <div class="documents-progress" hidden=move || d.progress.get().is_none()>
                        <label for="documents-progress">"Transferência"</label>
                        <progress id="documents-progress" max="100" value=move || d.progress.get().unwrap_or(0).to_string()></progress>
                        <span role="status" aria-live="polite">{move || d.progress.get().map(|p| format!("{p}% enviado")).unwrap_or_default()}</span>
                    </div>
                    <p class="documents-warning" hidden=move || d.pending.get().is_none() || d.busy.get()>
                        "A transferência anterior não terminou. Envie de novo: o mesmo envio será usado e nada será duplicado."
                    </p>
                    <div class="form-actions">
                        <button id="documents-send" type="submit" class="primary-button" disabled=move || d.busy.get()>
                            {move || if d.pending.get().is_some() { "Enviar o arquivo novamente" } else { "Enviar para verificação" }}</button>
                        <button id="documents-cancel-version" type="button" class="secondary-button" hidden=move || target().is_none()
                            disabled=move || d.busy.get() on:click=move |_| d.cancel_version()>"Anexar documento novo em vez disso"</button>
                    </div>
                </form>
            </section>
        </Show>
    }
}

#[component]
pub(super) fn UploadsPanel() -> impl IntoView {
    let d = documents();
    let uploads = move || {
        d.state
            .get()
            .map(|s| {
                s.uploads
                    .into_iter()
                    .filter(|u| u.status != "accepted" && u.status != "abandoned")
                    .take(8)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    view! {
        <Show when=move || !uploads().is_empty()>
            <section class="documents-card" aria-labelledby="documents-uploads-title">
                <h2 id="documents-uploads-title" tabindex="-1">"Seus envios em andamento ou não aceitos"</h2>
                <ul id="documents-uploads" class="history-list">
                    <For each=uploads key=|u| (u.id.clone(), u.status.clone()) let:u>
                        <li data-status=u.status.clone()>
                            <p><strong>{u.title.clone()}</strong>" · "{u.file_name.clone()}" · "{u.size_label.clone()}</p>
                            <p class="history-meta">{format!("{} · iniciado em {}", u.status_label, u.created_at)}</p>
                            <p class="documents-explanation">{u.explanation.clone()}</p>
                            {u.conflict.then(|| {
                                let document = u.document_id.clone().unwrap_or_default();
                                view! { <button type="button" class="secondary-button documents-compare" disabled=move || d.busy.get()
                                    on:click=move |_| d.open_document(document.clone())>"Comparar com a versão atual"</button> }
                            })}
                            {u.discardable.then(|| {
                                let upload = u.id.clone();
                                let asked = u.id.clone();
                                let confirmed = u.id.clone();
                                let file = u.file_name.clone();
                                let asking = move || d.confirm_discard.get().as_deref() == Some(asked.as_str());
                                view! {
                                    <button type="button" class="secondary-button documents-discard" disabled=move || d.busy.get()
                                        hidden=asking.clone()
                                        aria-label=format!("Descartar o envio de {file}")
                                        on:click=move |_| d.ask_discard(upload.clone())>"Descartar este envio"</button>
                                    <Show when=asking>
                                        <div class="documents-confirm" role="group" aria-labelledby="documents-discard-question">
                                            <p id="documents-discard-question"><strong>"Descartar este envio?"</strong></p>
                                            <p>"O descarte é definitivo: o arquivo sai da quarentena, nada é registrado e o envio deixa de contar no seu limite. Para ter o documento, você precisará enviar o arquivo de novo. Se preferir esperar, a equipe de operação ainda pode retomar a inspeção até o encerramento."</p>
                                            <div class="form-actions">
                                                <button id="documents-discard-confirm" type="button" class="primary-button" disabled=move || d.busy.get()
                                                    on:click={let confirmed = confirmed.clone(); move |_| d.discard(confirmed.clone())}>"Confirmar o descarte"</button>
                                                <button id="documents-discard-keep" type="button" class="secondary-button" disabled=move || d.busy.get()
                                                    on:click=move |_| d.keep_upload()>"Manter o envio"</button>
                                            </div>
                                        </div>
                                    </Show>
                                }
                            })}
                        </li>
                    </For>
                </ul>
            </section>
        </Show>
    }
}

#[component]
pub(super) fn DocumentsList() -> impl IntoView {
    let d = documents();
    let list = move || d.state.get().map(|s| s.documents).unwrap_or_default();
    view! {
        <section class="documents-card" aria-labelledby="documents-list-title">
            <h2 id="documents-list-title">"Documentos da referência"</h2>
            <p hidden=move || !list().is_empty()>"Nenhum documento anexado nesta referência."</p>
            <ul id="documents-list" class="documents-list">
                <For each=list key=|doc| (doc.id.clone(), doc.version) let:doc>
                    <li data-active=doc.active.to_string()>
                        <p class="documents-name"><strong>{doc.title.clone()}</strong>
                            <span class="documents-badge">{format!("Versão {}", doc.current_number)}</span>
                            <span class="documents-badge" data-status=if doc.active { "active" } else { "withdrawn" }>{doc.status_label.clone()}</span></p>
                        <p class="history-meta">{format!("{} · {} · {} · atualizado em {}", doc.category_label, doc.media_label, doc.size_label, doc.updated_at)}</p>
                        {
                            let id = doc.id.clone();
                            let title = doc.title.clone();
                            view! { <button type="button" class="secondary-button documents-open" disabled=move || d.busy.get()
                                aria-label=format!("Abrir versões de {title}")
                                on:click=move |_| d.open_document(id.clone())>"Abrir versões"</button> }
                        }
                    </li>
                </For>
            </ul>
        </section>
    }
}

#[component]
fn VersionItem(version: VersionView, title: String) -> impl IntoView {
    let d = documents();
    let id = version.id.clone();
    let preview_id = version.id.clone();
    let label = format!("{title}, versão {}", version.number);
    let download_label = format!("Baixar versão {} de {title}", version.number);
    let preview_label = format!("Ver prévia da versão {} de {title}", version.number);
    view! {
        <li class="documents-version" data-active=version.active.to_string()>
            <p class="documents-name"><strong>{format!("Versão {}", version.number)}</strong>
                {version.active.then(|| view! { <span class="documents-badge" data-status="active">"Ativa"</span> })}</p>
            <p>{version.original_name.clone()}" · "{version.media_label.clone()}" · "{version.size_label.clone()}</p>
            <p>{version.description.clone()}</p>
            <p class="history-meta">{format!("Enviada por {} em {} · aprovada em {}", version.author, version.received_at, version.accepted_at)}</p>
            {match version.served_sha256.clone() {
                Some(served) => view! {
                    <p class="history-hash">"SHA-256 do original enviado "<span class="documents-hash">{version.sha256.clone()}</span></p>
                    <p class="history-hash">"SHA-256 da cópia segura (arquivo baixado) "<span class="documents-served-hash">{served}</span></p>
                    <p class="history-note documents-copy-note">"Esta versão é entregue como cópia segura do PDF, só com as páginas. Assinaturas digitais embutidas no PDF não valem na cópia; o original fica guardado no sistema, sem download."</p>
                }.into_any(),
                None => view! {
                    <p class="history-hash">"SHA-256 "<span class="documents-hash">{version.sha256.clone()}</span></p>
                }.into_any(),
            }}
            {(!version.downloadable).then(|| view! {
                <p class="history-note">"Versão em PDF registrada antes da conversão para cópia segura: não pode ser baixada. Envie o arquivo de novo como nova versão."</p>
            })}
            <div class="form-actions">
                <button type="button" class="secondary-button documents-download" aria-label=download_label disabled=move || d.busy.get()
                    hidden=!version.downloadable
                    on:click=move |_| d.link(id.clone(), false, String::new())>"Baixar"</button>
                {version.previewable.then(|| view! {
                    <button type="button" class="secondary-button documents-preview" aria-label=preview_label disabled=move || d.busy.get()
                        on:click=move |_| d.link(preview_id.clone(), true, label.clone())>"Ver prévia"</button>
                })}
            </div>
        </li>
    }
}

#[component]
pub(super) fn DetailPanel() -> impl IntoView {
    let d = documents();
    let detail = move || d.detail();
    let summary = move || detail().map(|x| x.summary);
    let can_change = move || d.can_attach() && summary().is_some_and(|s| s.active);
    let conflicts = move || {
        let Some(id) = summary().map(|s| s.id) else {
            return vec![];
        };
        d.state
            .get()
            .map(|s| {
                s.uploads
                    .into_iter()
                    .filter(|u| u.conflict && u.document_id.as_deref() == Some(&id))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let kinds = move || d.state.get().map(|s| s.signature_kinds).unwrap_or_default();
    view! {
        <section id="documents-detail" class="documents-card" aria-labelledby="documents-detail-title">
            <h2 id="documents-detail-title" tabindex="-1">{move || summary().map(|s| s.title).unwrap_or_default()}</h2>
            <p class="history-meta">{move || summary().map(|s| format!("{} · {} · versão ativa {}", s.category_label, s.status_label, s.current_number)).unwrap_or_default()}</p>
            <p class="documents-warning" hidden=move || detail().is_none_or(|x| x.withdrawn_reason.is_none())>
                {move || detail().and_then(|x| x.withdrawn_reason).map(|r| format!("Documento retirado: {r}. As versões continuam disponíveis para consulta.")).unwrap_or_default()}</p>
            <For each=conflicts key=|u| u.id.clone() let:u>
                <div class="history-conflict documents-conflict">
                    <h3>"Outra versão foi registrada antes do seu arquivo"</h3>
                    <p>{format!("Seu arquivo {} ({}) passou pela verificação, mas foi preparado sobre uma versão anterior. Confira a versão ativa abaixo e decida.", u.file_name, u.size_label)}</p>
                    {
                        let register = u.id.clone();
                        let abandon = u.id.clone();
                        view! { <div class="form-actions">
                            <button type="button" class="primary-button documents-register" disabled=move || d.busy.get()
                                on:click=move |_| { if let Some(s) = summary() { d.resolve(register.clone(), ConflictDecision::Register, s.version); } }>
                                {move || format!("Registrar meu arquivo como versão {}", summary().map(|s| s.current_number + 1).unwrap_or_default())}</button>
                            <button type="button" class="secondary-button documents-abandon" disabled=move || d.busy.get()
                                on:click=move |_| { if let Some(s) = summary() { d.resolve(abandon.clone(), ConflictDecision::Abandon, s.version); } }>"Descartar meu envio"</button>
                        </div> }
                    }
                </div>
            </For>
            <div class="form-actions" hidden=move || !can_change()>
                <button id="documents-new-version" type="button" class="primary-button" disabled=move || d.busy.get()
                    on:click=move |_| { if let Some(s) = summary() { d.start_version(s); } }>"Enviar nova versão"</button>
            </div>
            <Show when=move || d.preview.get().is_some()>
                <figure class="documents-preview-figure">
                    <img id="documents-preview-image" src=move || d.preview.get().map(|p| p.0).unwrap_or_default()
                        alt=move || d.preview.get().map(|p| format!("Prévia de {}", p.1)).unwrap_or_default()/>
                    <figcaption>{move || d.preview.get().map(|p| format!("Prévia de {}. O endereço vale por 2 minutos.", p.1)).unwrap_or_default()}</figcaption>
                </figure>
            </Show>
            <h3>"Versões"</h3>
            <ol id="documents-versions" class="documents-list">
                <For each=move || detail().map(|x| x.versions).unwrap_or_default() key=|v| (v.id.clone(), v.active) let:v>
                    <VersionItem version=v title=summary().map(|s| s.title).unwrap_or_default()/>
                </For>
            </ol>
            <h3>"Assinaturas externas"</h3>
            <p class="history-note">"Assinatura registrada não é aprovação interna. Ela vale somente para a versão e o hash indicados e não foi verificada pelo sistema."</p>
            <p hidden=move || detail().is_some_and(|x| !x.signatures.is_empty())>"Nenhuma assinatura registrada."</p>
            <ul id="documents-signatures" class="history-list">
                <For each=move || detail().map(|x| x.signatures).unwrap_or_default() key=|s| (s.id.clone(), s.applies_to_active) let:s>
                    <li data-applies=s.applies_to_active.to_string()>
                        <p><strong>{s.signer_name.clone()}</strong>" · "{s.signer_role.clone()}</p>
                        <p class="history-meta">{format!("{} em {} · versão {} · registrada por {} em {}", s.kind_label, s.signed_at, s.version_number, s.recorded_by, s.recorded_at)}</p>
                        <p class="history-hash">{format!("SHA-256 {}", s.sha256)}</p>
                        <p class=if s.applies_to_active { "documents-explanation" } else { "documents-warning" }>{if s.applies_to_active {
                            "Refere-se à versão ativa.".to_owned()
                        } else {
                            format!("Não se aplica à versão ativa: refere-se à versão {}.", s.version_number)
                        }}</p>
                        <p class="history-meta">{s.verification_label.clone()}</p>
                    </li>
                </For>
            </ul>
            <Show when=can_change>
                <details class="documents-more">
                    <summary>"Registrar assinatura externa"</summary>
                    <form method="post" action="/documentos" novalidate=true on:submit=move |e| { e.prevent_default(); d.sign(); }>
                        <div class="documents-grid">
                            <div class="field">
                                <label for="documents-sig-version">"Versão assinada"</label>
                                <select id="documents-sig-version" disabled=move || d.busy.get() prop:value=move || d.sig_version.get()
                                    on:change=move |e| {
                                        let id = event_target_value(&e);
                                        if let Some(v) = detail().and_then(|x| x.versions.into_iter().find(|v| v.id == id)) { d.sig_hash.set(v.sha256); }
                                        d.sig_version.set(id);
                                    }>
                                    <For each=move || detail().map(|x| x.versions).unwrap_or_default() key=|v| v.id.clone()
                                        children=move |v| view! { <option value=v.id>{format!("Versão {}", v.number)}</option> }/>
                                </select>
                            </div>
                            <div class="field">
                                <label for="documents-sig-kind">"Tipo"</label>
                                <select id="documents-sig-kind" disabled=move || d.busy.get() prop:value=move || d.sig_kind.get()
                                    on:change=move |e| d.sig_kind.set(event_target_value(&e))>
                                    <For each=kinds key=|c| c.value.clone() children=move |c| view! { <option value=c.value>{c.label}</option> }/>
                                </select>
                            </div>
                            <div class="field">
                                <label for="documents-sig-name">"Quem assinou"</label>
                                <input id="documents-sig-name" type="text" maxlength="160" disabled=move || d.busy.get()
                                    prop:value=move || d.sig_name.get() on:input=move |e| d.sig_name.set(event_target_value(&e))/>
                            </div>
                            <div class="field">
                                <label for="documents-sig-role">"Função"</label>
                                <input id="documents-sig-role" type="text" maxlength="120" disabled=move || d.busy.get()
                                    prop:value=move || d.sig_role.get() on:input=move |e| d.sig_role.set(event_target_value(&e))/>
                            </div>
                            <div class="field">
                                <label for="documents-sig-date">"Data da assinatura"</label>
                                <input id="documents-sig-date" type="date" disabled=move || d.busy.get()
                                    prop:value=move || d.sig_date.get() on:input=move |e| d.sig_date.set(event_target_value(&e))/>
                            </div>
                        </div>
                        <div class="field">
                            <label for="documents-sig-hash">"Hash SHA-256 do arquivo assinado"</label>
                            <input id="documents-sig-hash" type="text" maxlength="64" spellcheck="false" disabled=move || d.busy.get()
                                aria-describedby="documents-sig-hash-hint"
                                prop:value=move || d.sig_hash.get() on:input=move |e| d.sig_hash.set(event_target_value(&e))/>
                            <p id="documents-sig-hash-hint" class="field-hint">"Preenchido com o hash do arquivo enviado nesta versão (em PDF, o original, não a cópia segura). Confira com o arquivo assinado: se forem diferentes, a assinatura não se refere a esta versão e será recusada."</p>
                        </div>
                        <div class="form-actions"><button id="documents-sign" type="submit" class="primary-button" disabled=move || d.busy.get()>"Registrar assinatura"</button></div>
                    </form>
                </details>
                <details class="documents-more">
                    <summary>"Retirar documento"</summary>
                    <p>"A retirada é definitiva: o documento deixa de receber versões e assinaturas, mas tudo continua guardado e disponível para consulta."</p>
                    <form method="post" action="/documentos" novalidate=true on:submit=move |e| { e.prevent_default(); d.withdraw(); }>
                        <div class="field">
                            <label for="documents-withdraw-reason">"Motivo da retirada"</label>
                            <textarea id="documents-withdraw-reason" rows="2" maxlength="500" disabled=move || d.busy.get()
                                prop:value=move || d.withdraw_reason.get() on:input=move |e| d.withdraw_reason.set(event_target_value(&e))></textarea>
                        </div>
                        <div class="form-actions"><button id="documents-withdraw" type="submit" class="secondary-button" disabled=move || d.busy.get()>"Retirar documento"</button></div>
                    </form>
                </details>
            </Show>
        </section>
    }
}
