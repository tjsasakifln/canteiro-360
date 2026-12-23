//! Programa de teste do isolamento do leitor de PDF (revisão 010-fix4, I2). Não faz
//! parte do servidor: os testes o compilam e o executam como o servidor executa o
//! leitor. Instala o mesmo isolamento do leitor ([`canteiro_pdf::sandbox::confine`]) e
//! tenta a operação pedida na entrada padrão. Com o filtro, a tentativa termina o
//! processo com `SIGSYS`; `nenhuma` só responde. `descritor N` tenta mapear o descritor
//! `N` herdado (o filtro permite `mmap` com descritor; o isolamento precisa tê-lo
//! fechado), `aborta` chama `abort` e `pilha` esgota a pilha (revisão 010-fix5, I1 e m2).
use std::io::{BufRead, Write};

/// Mapeia uma página do descritor: consegue só se ele estiver aberto.
fn mapped(fd: i32) -> std::io::Result<usize> {
    // SAFETY: `mmap` sem endereço fixo, de uma página, só leitura; o resultado é desfeito
    // na hora e nunca lido.
    #[allow(unsafe_code)]
    unsafe {
        let page = libc::mmap(
            std::ptr::null_mut(),
            4096,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            fd,
            0,
        );
        if page == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        libc::munmap(page, 4096);
    }
    Ok(0)
}

/// Recursão sem fim que o otimizador não elimina.
fn deep(n: usize) -> usize {
    let buffer = std::hint::black_box([n as u8; 1024]);
    if std::hint::black_box(n) == usize::MAX {
        return 0;
    }
    deep(n + 1) + usize::from(buffer[0])
}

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
        "descritor" => mapped(argument.parse().unwrap_or(-1)),
        "aborta" => std::process::abort(),
        "pilha" => Ok(deep(1)),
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
