//! Programa de teste do isolamento do leitor de PDF (revisão 010-fix4, I2). Não faz
//! parte do servidor: os testes o compilam e o executam como o servidor executa o
//! leitor. Instala o mesmo isolamento do leitor ([`canteiro_pdf::sandbox::confine`]) e
//! tenta a operação pedida na entrada padrão. Com o filtro, a tentativa termina o
//! processo com `SIGSYS`; `nenhuma` só responde.
use std::io::{BufRead, Write};

fn main() {
    let filtered = std::env::args().nth(1).as_deref() != Some("sem-filtro");
    if filtered && canteiro_pdf::sandbox::confine().is_err() {
        std::process::exit(canteiro_pdf::sandbox::CONFINEMENT_EXIT);
    }
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    let (operation, argument) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    let result = match operation {
        "ambiente" => std::fs::read(format!("/proc/{argument}/environ")).map(|b| b.len()),
        "rede" => {
            std::net::TcpStream::connect(("127.0.0.1", argument.parse().unwrap_or(1))).map(|_| 0)
        }
        "arquivo" => std::fs::read(argument).map(|b| b.len()),
        _ => Ok(0),
    };
    let mut out = std::io::stdout().lock();
    let _ = writeln!(
        out,
        "{operation}: {}",
        if result.is_ok() {
            "conseguiu"
        } else {
            "falhou"
        }
    );
    let _ = out.flush();
}
