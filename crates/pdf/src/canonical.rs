//! Leitura estrita da cópia canônica (revisão 010-fix4, I4).
//!
//! A cópia que o processo filho devolve não é confiável: um segundo filho, novo e com os
//! mesmos limites, a confere de novo com a mesma lista de permissão e a mesma tipagem
//! usadas para produzi-la
//! ([`crate::copy::conforms`]). Para isso a cópia é lida aqui, sem o [`lopdf`]: só a
//! forma que a escrita canônica produz é aceita (cabeçalho, objetos numerados em
//! sequência, cadeias em hexadecimal, `/Length` direto, uma tabela de referências e o
//! trailer com `/Size` e `/Root`). Qualquer outra forma é recusa. A leitura não é
//! recursiva além do aninhamento permitido e conta valores, objetos e bytes. O custo de
//! memória cresce com os valores (por volta de 350 MiB para 1 milhão de valores, medido
//! na rodada 6), por isso a leitura roda no segundo filho, sob o teto de memória dele.
#![forbid(unsafe_code)]
use canteiro_domain::documents::{MAX_SERVED_BYTES, Rejection};
use lopdf::{Dictionary, Document, Object, Stream, StringFormat};

/// Valores (números, nomes, cadeias, listas, dicionários e referências) na cópia no
/// máximo. Conferida no segundo filho, que tem o mesmo teto de memória do primeiro.
pub const MAX_VALUES: usize = 2_000_000;
/// Aninhamento de listas e dicionários, como na escrita.
const MAX_NESTING: usize = 40;

fn refuse() -> Rejection {
    Rejection::Uninspectable
}

struct Reader<'a> {
    input: &'a [u8],
    at: usize,
    values: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a [u8] {
        &self.input[self.at..]
    }

    fn expect(&mut self, literal: &[u8]) -> Result<(), Rejection> {
        if self.rest().starts_with(literal) {
            self.at += literal.len();
            Ok(())
        } else {
            Err(refuse())
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.at).copied()
    }

    fn count(&mut self) -> Result<(), Rejection> {
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(refuse());
        }
        Ok(())
    }

    /// Número sem sinal decimal, sem zeros à esquerda (exceto o próprio zero).
    fn unsigned(&mut self) -> Result<u64, Rejection> {
        let digits = self
            .rest()
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 || digits > 19 || (digits > 1 && self.rest()[0] == b'0') {
            return Err(refuse());
        }
        let text = std::str::from_utf8(&self.rest()[..digits]).map_err(|_| refuse())?;
        let value = text.parse::<u64>().map_err(|_| refuse())?;
        self.at += digits;
        Ok(value)
    }

    fn object_number(&mut self) -> Result<u32, Rejection> {
        u32::try_from(self.unsigned()?).map_err(|_| refuse())
    }

    fn value(&mut self, depth: usize) -> Result<Object, Rejection> {
        if depth > MAX_NESTING {
            return Err(refuse());
        }
        self.count()?;
        let rest = self.rest();
        if rest.starts_with(b"null") {
            self.at += 4;
            return Ok(Object::Null);
        }
        if rest.starts_with(b"true") {
            self.at += 4;
            return Ok(Object::Boolean(true));
        }
        if rest.starts_with(b"false") {
            self.at += 5;
            return Ok(Object::Boolean(false));
        }
        match self.peek().ok_or_else(refuse)? {
            b'/' => {
                self.at += 1;
                Ok(Object::Name(self.name()?))
            }
            b'<' if rest.starts_with(b"<<") => self.dictionary(depth).map(Object::Dictionary),
            b'<' => {
                self.at += 1;
                let mut bytes = Vec::new();
                loop {
                    match self.peek().ok_or_else(refuse)? {
                        b'>' => {
                            self.at += 1;
                            break;
                        }
                        _ => {
                            let pair = self.rest().get(..2).ok_or_else(refuse)?;
                            bytes.push(hex_pair(pair)?);
                            self.at += 2;
                        }
                    }
                }
                Ok(Object::String(bytes, StringFormat::Hexadecimal))
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(Object::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    match self.peek().ok_or_else(refuse)? {
                        b' ' => self.at += 1,
                        b']' => {
                            self.at += 1;
                            return Ok(Object::Array(items));
                        }
                        _ => return Err(refuse()),
                    }
                }
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err(refuse()),
        }
    }

    /// Inteiro, real (sem expoente) ou referência `N 0 R`.
    fn number(&mut self) -> Result<Object, Rejection> {
        let start = self.at;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.at += 1;
        }
        let whole = self.unsigned()?;
        if self.peek() == Some(b'.') {
            self.at += 1;
            let digits = self
                .rest()
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if digits == 0 || digits > 8 {
                return Err(refuse());
            }
            self.at += digits;
            let text = std::str::from_utf8(&self.input[start..self.at]).map_err(|_| refuse())?;
            let real = text.parse::<f64>().map_err(|_| refuse())?;
            return Ok(Object::Real(real));
        }
        if !negative && self.rest().starts_with(b" 0 R") {
            self.at += 4;
            let number = u32::try_from(whole).map_err(|_| refuse())?;
            return Ok(Object::Reference((number, 0)));
        }
        let value = i64::try_from(whole).map_err(|_| refuse())?;
        Ok(Object::Integer(if negative { -value } else { value }))
    }

    fn name(&mut self) -> Result<Vec<u8>, Rejection> {
        let mut out = Vec::new();
        while let Some(b) = self.peek() {
            if b == b'#' {
                let pair = self.rest().get(1..3).ok_or_else(refuse)?;
                out.push(hex_pair(pair)?);
                self.at += 3;
            } else if (0x21..=0x7e).contains(&b)
                && !matches!(
                    b,
                    b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
                )
            {
                out.push(b);
                self.at += 1;
            } else {
                break;
            }
        }
        Ok(out)
    }

    fn dictionary(&mut self, depth: usize) -> Result<Dictionary, Rejection> {
        self.expect(b"<<")?;
        let mut out = Dictionary::new();
        loop {
            if self.rest().starts_with(b" >>") {
                self.at += 3;
                return Ok(out);
            }
            self.expect(b" /")?;
            let key = self.name()?;
            self.expect(b" ")?;
            let value = self.value(depth + 1)?;
            if out.has(&key) {
                return Err(refuse());
            }
            out.set(key, value);
        }
    }
}

fn hex_pair(pair: &[u8]) -> Result<u8, Rejection> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(refuse()),
    };
    Ok(digit(pair[0])? << 4 | digit(pair[1])?)
}

/// Lê a cópia canônica como documento em memória: objetos numerados a partir de 1 e o
/// trailer com `/Root`. Forma diferente da escrita canônica, tabela de referências que
/// não confere ou limite excedido: recusa.
pub fn read(copy: &[u8]) -> Result<Document, Rejection> {
    if copy.len() as u64 > MAX_SERVED_BYTES {
        return Err(refuse());
    }
    let mut reader = Reader {
        input: copy,
        at: 0,
        values: 0,
    };
    reader.expect(b"%PDF-1.7\n")?;
    let mut doc = Document::new();
    doc.version = "1.7".to_owned();
    let mut offsets = Vec::new();
    while !reader.rest().starts_with(b"xref\n") {
        offsets.push(reader.at);
        let number = reader.object_number()?;
        if number as usize != offsets.len() || offsets.len() > crate::copy::MAX_OBJECTS {
            return Err(refuse());
        }
        reader.expect(b" 0 obj\n")?;
        let mut object = reader.value(0)?;
        if reader.rest().starts_with(b"\nstream\n") {
            reader.at += 8;
            let Object::Dictionary(dict) = object else {
                return Err(refuse());
            };
            // A escrita põe `/Length` direto e em primeiro lugar.
            let length = match dict.iter().next() {
                Some((key, Object::Integer(n))) if key.as_slice() == b"Length" && *n >= 0 => {
                    usize::try_from(*n).map_err(|_| refuse())?
                }
                _ => return Err(refuse()),
            };
            let data = reader.rest().get(..length).ok_or_else(refuse)?.to_vec();
            reader.at += length;
            reader.expect(b"\nendstream")?;
            object = Object::Stream(Stream::new(dict, data));
        }
        reader.expect(b"\nendobj\n")?;
        doc.objects.insert((number, 0), object);
    }
    let xref = reader.at;
    let total = offsets.len() + 1;
    reader.expect(format!("xref\n0 {total}\n0000000000 65535 f\r\n").as_bytes())?;
    for offset in &offsets {
        reader.expect(format!("{offset:010} 00000 n\r\n").as_bytes())?;
    }
    reader.expect(format!("trailer\n<< /Size {total} /Root ").as_bytes())?;
    let root = reader.object_number()?;
    reader.expect(format!(" 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes())?;
    if !reader.rest().is_empty() || root == 0 || root as usize > offsets.len() {
        return Err(refuse());
    }
    doc.trailer.set("Root", Object::Reference((root, 0)));
    doc.max_id = u32::try_from(offsets.len()).map_err(|_| refuse())?;
    Ok(doc)
}
