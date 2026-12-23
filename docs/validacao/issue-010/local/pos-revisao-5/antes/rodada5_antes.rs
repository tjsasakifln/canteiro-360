//! Rodada 5 da issue 10: os cenários dos achados da revisão 010-fix4 contra o código
//! anterior (60662af). Dados fictícios.
use canteiro_domain::documents::samples;
use canteiro_pdf::sandbox::{Failure, Outcome, Sandbox, parse};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("r5-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

/// I2: o filho não lê o ambiente do pai, não abre conexão e não lê arquivo guardado.
#[test]
fn r5_child_cannot_read_parent_environment_network_or_storage() {
    let dir = scratch("isolamento");
    let storage = dir.join("armazenamento");
    std::fs::create_dir_all(&storage).unwrap();
    std::fs::set_permissions(&storage, std::fs::Permissions::from_mode(0o700)).unwrap();
    let stored = storage.join("objeto");
    std::fs::write(&stored, b"conteudo ficticio de outra empresa").unwrap();
    std::fs::set_permissions(&stored, std::fs::Permissions::from_mode(0o600)).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = dir.join("sonda");
    std::fs::write(
        &script,
        "#!/bin/bash\nread -r port\nread -r file\n{ exec 3</proc/$PPID/environ; } 2>/dev/null && echo environ=aberto || echo environ=negado\n{ exec 4<>/dev/tcp/127.0.0.1/$port; } 2>/dev/null && echo rede=aberta || echo rede=negada\n{ exec 5<\"$file\"; } 2>/dev/null && echo arquivo=aberto || echo arquivo=negado\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let probe = Sandbox::new(&script).unwrap();
    let input = format!("{port}\n{}\n", stored.display());
    let (_, answer) = probe
        .exchange(input.as_bytes(), &AtomicBool::new(false))
        .unwrap();
    let text = String::from_utf8(answer.unwrap()).unwrap();
    println!("{text}");
    drop(listener);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(text.contains("environ=negado"), "{text}");
    assert!(text.contains("rede=negada"), "{text}");
    assert!(text.contains("arquivo=negado"), "{text}");
}

/// I3: programa ausente no momento da execução aparece como indisponível.
#[test]
fn r5_missing_program_is_unavailable() {
    let dir = scratch("ausente");
    let program = dir.join("canteiro-pdf-sandbox");
    std::fs::copy("/bin/true", &program).unwrap();
    let sandbox = Sandbox::new(&program).unwrap();
    std::fs::remove_file(&program).unwrap();
    let outcome = sandbox.copy(&samples::pdf("x"), &AtomicBool::new(false));
    println!("programa apagado: {outcome:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(outcome, Outcome::Failed(Failure::Unavailable));
}

/// I4: resposta de um leitor de outra versão (o cabeçalho não identifica a versão do
/// programa) é recusada.
#[test]
fn r5_answer_from_other_program_version_is_refused() {
    let copy = canteiro_pdf::copy::rewrite(&samples::pdf("x"), &AtomicBool::new(false)).unwrap();
    let mut answer = format!("canteiro-pdf-sandbox 1\ncopia {} 0 0\n", copy.len()).into_bytes();
    answer.extend_from_slice(&copy);
    let outcome = parse(&answer);
    println!("resposta com cabeçalho sem versão do programa: {:?}", matches!(outcome, Outcome::Copied(..)));
    assert!(!matches!(outcome, Outcome::Copied(..)), "aceita sem versão do programa");
}

/// m4: nomes fora do conjunto da norma, nomes longos e textos de sistema de caracteres
/// não imprimíveis não chegam à cópia.
#[test]
fn r5_names_and_texts_outside_closed_sets_are_dropped() {
    let long = "N".repeat(400);
    let mut objects = samples::page_objects_for_tests();
    objects[4] = format!("<< /Type /Font /Subtype /Bogus /BaseFont /{long} >>").into_bytes();
    let copy = canteiro_pdf::copy::rewrite(&samples::pdf_from(&objects, ""), &AtomicBool::new(false)).unwrap();
    let text = String::from_utf8_lossy(&copy).into_owned();
    let font = text.lines().find(|l| l.contains("/Font")).unwrap_or_default().to_owned();
    println!("fonte copiada: {}", font.chars().take(160).collect::<String>());
    assert!(!text.contains("/Bogus"), "subtipo fora da norma copiado");
    assert!(!text.contains(&long), "nome de 400 bytes copiado");
}

/// m2: um neto que segura a saída padrão não prende a vaga do pai.
#[test]
fn r5_grandchild_holding_output_does_not_hold_the_parent() {
    let dir = scratch("neto");
    let script = dir.join("neto");
    std::fs::write(&script, "#!/bin/bash\ncat >/dev/null\n(sleep 6) &\nexit 0\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let probe = Sandbox::new(&script).unwrap();
    let started = std::time::Instant::now();
    let outcome = probe.copy(b"entrada", &AtomicBool::new(false));
    let elapsed = started.elapsed();
    println!("neto com a saída aberta: {outcome:?} em {elapsed:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(elapsed < std::time::Duration::from_secs(4), "{elapsed:?}");
}
