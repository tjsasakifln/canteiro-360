//! Medida do pico de memória do servidor ao inspecionar um PDF (revisão 010-fix5, I4).
//! Não faz parte do servidor: o teste `conformance_peak` o executa num processo próprio,
//! para que a memória dos outros testes e da montagem do arquivo não entre na medida.
//!
//! Uso: `conformance_peak <leitor isolado> <arquivo> <modo>`, com modo `servidor` (o que
//! o servidor faz com o original: cópia e conferência pelos filhos, verificação da cópia
//! no servidor) ou `conferencia-no-pai` (o arquivo é a cópia, conferida no próprio
//! processo, como o servidor fazia até a rodada 5).
//! Escreve o resultado e o crescimento do pico de memória residente em KiB.
use std::sync::atomic::AtomicBool;

fn peak_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|l| l.strip_prefix("VmHWM:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        })
        .unwrap_or(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [program, file, mode] = args.as_slice() else {
        eprintln!("uso: conformance_peak <leitor> <arquivo> <servidor|conferencia-no-pai>");
        std::process::exit(64);
    };
    let bytes = std::fs::read(file).expect("arquivo de teste");
    let sandbox = canteiro_pdf::sandbox::Sandbox::new(program).expect("leitor isolado");
    let cancel = AtomicBool::new(false);
    let before = peak_kib();
    let started = std::time::Instant::now();
    let result = match mode.as_str() {
        "servidor" => match sandbox.copy(&bytes, &cancel) {
            canteiro_pdf::sandbox::Outcome::Copied(copy, _) => {
                canteiro_domain::documents::pdf::verify(&copy, &cancel)
                    .map(|()| format!("cópia de {} bytes aceita", copy.len()))
                    .unwrap_or_else(|r| format!("cópia recusada na verificação: {r:?}"))
            }
            other => format!("{other:?}"),
        },
        "conferencia-no-pai" => format!("{:?}", canteiro_pdf::copy::conforms(&bytes, &cancel)),
        other => {
            eprintln!("modo desconhecido: {other}");
            std::process::exit(64);
        }
    };
    println!(
        "{mode}: {result} em {:?}, pico cresceu {} KiB",
        started.elapsed(),
        peak_kib().saturating_sub(before)
    );
}
