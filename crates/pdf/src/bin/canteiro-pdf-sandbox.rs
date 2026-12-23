//! Leitor isolado de PDF: lê o original na entrada padrão e responde com a cópia segura
//! ou a recusa (protocolo em `canteiro_pdf::sandbox`). Iniciado só pelo servidor, com
//! limites de sistema, ambiente vazio e prazo.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Alocador do sistema com teto de memória viva. Ao passar do teto próprio, o processo
/// termina na hora com [`MEMORY_EXIT`](canteiro_pdf::sandbox::MEMORY_EXIT), atribuído ao
/// arquivo. Quando o sistema nega memória abaixo do teto (máquina sem memória,
/// contabilidade estrita, espaço de endereçamento fragmentado), termina com
/// [`SYSTEM_MEMORY_EXIT`](canteiro_pdf::sandbox::SYSTEM_MEMORY_EXIT), falha do servidor
/// (revisão 010-fix5, I2). Em ambos os casos sem desenrolar a pilha.
struct Bounded;

static LIVE: AtomicUsize = AtomicUsize::new(0);

fn exit(code: i32) -> ! {
    // SAFETY: `_exit` encerra o processo sem rodar código do programa nem alocar; é a
    // única saída segura de dentro do alocador.
    #[allow(unsafe_code)]
    unsafe {
        libc::_exit(code)
    }
}

/// O sistema negou memória: a conta viva já foi conferida abaixo do teto em `reserve`.
fn exhausted() -> ! {
    exit(canteiro_pdf::sandbox::SYSTEM_MEMORY_EXIT)
}

fn reserve(size: usize) {
    let before = LIVE.fetch_add(size, Ordering::Relaxed);
    if before.saturating_add(size) > canteiro_pdf::sandbox::HEAP_BYTES {
        exit(canteiro_pdf::sandbox::MEMORY_EXIT);
    }
}

// SAFETY: cada método repassa ao alocador do sistema exatamente os argumentos recebidos,
// com os mesmos contratos de `GlobalAlloc`; a contagem não muda ponteiros nem tamanhos.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Bounded {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        reserve(layout.size());
        // SAFETY: contrato de `GlobalAlloc::alloc` repassado sem mudança.
        let pointer = unsafe { System.alloc(layout) };
        if pointer.is_null() {
            exhausted();
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        reserve(layout.size());
        // SAFETY: contrato de `GlobalAlloc::alloc_zeroed` repassado sem mudança.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if pointer.is_null() {
            exhausted();
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: contrato de `GlobalAlloc::dealloc` repassado sem mudança.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > layout.size() {
            reserve(new_size - layout.size());
        } else {
            LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        // SAFETY: contrato de `GlobalAlloc::realloc` repassado sem mudança.
        let pointer = unsafe { System.realloc(pointer, layout, new_size) };
        if pointer.is_null() {
            exhausted();
        }
        pointer
    }
}

#[global_allocator]
static ALLOCATOR: Bounded = Bounded;

fn main() {
    std::process::exit(canteiro_pdf::sandbox::child_main());
}
