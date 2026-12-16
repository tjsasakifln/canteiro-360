//! Arquivos fictícios gerados em memória para testes e demonstrações. Nenhum conteúdo
//! real de cliente; o arquivo de teste antivírus é montado em partes e nunca gravado
//! no repositório.
use miniz_oxide::deflate::compress_to_vec_zlib;

/// Objeto de fluxo com dicionário adicional e dados já codificados.
pub fn stream_object(dictionary: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< /Length {} {dictionary} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// Monta um PDF com os objetos informados (numerados a partir de 1) e tabela de referências.
pub fn pdf_from(objects: &[Vec<u8>], trailer_extra: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R {trailer_extra} >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii)
        .flat_map(|c| match c {
            '(' | ')' | '\\' => vec!['\\', c],
            _ => vec![c],
        })
        .collect()
}

fn page_objects(text: &str) -> Vec<Vec<u8>> {
    let content = format!("BT /F1 18 Tf 72 760 Td ({}) Tj ET", escape(text));
    vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream_object(
            "/Filter /FlateDecode",
            &compress_to_vec_zlib(content.as_bytes(), 6),
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]
}

/// PDF de uma página com texto, conteúdo compactado e sem conteúdo ativo.
pub fn pdf(text: &str) -> Vec<u8> {
    pdf_from(&page_objects(text), "")
}

/// Catálogo com ação de abertura em JavaScript escondido dentro de fluxo de objetos
/// compactado: nenhum nome ativo aparece em texto claro no arquivo.
pub fn pdf_compressed_javascript() -> Vec<u8> {
    let catalog = b"<< /Type /Catalog /Pages 2 0 R /OpenAction 7 0 R >>";
    let action = b"<< /S /JavaScript /JS (app.alert\\(1\\)) >>";
    let header = format!("1 0 7 {} ", catalog.len() + 1);
    let mut body = header.clone().into_bytes();
    body.extend_from_slice(catalog);
    body.push(b' ');
    body.extend_from_slice(action);
    let mut objects = page_objects("Documento ficticio");
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    objects.push(stream_object(
        &format!(
            "/Type /ObjStm /N 2 /First {} /Filter /FlateDecode",
            header.len()
        ),
        &compress_to_vec_zlib(&body, 6),
    ));
    pdf_from(&objects, "")
}

/// Ação ativa com o nome disfarçado por códigos hexadecimais, em texto claro.
pub fn pdf_disguised_launch() -> Vec<u8> {
    let mut objects = page_objects("Documento ficticio");
    objects[0] =
        b"<< /Type /Catalog /Pages 2 0 R /OpenAct#69on << /S /Laun#63h /F (calc.exe) >> >>"
            .to_vec();
    pdf_from(&objects, "")
}

/// Ações adicionais (/AA) dentro de fluxo compactado com dois filtros encadeados.
pub fn pdf_chained_additional_actions() -> Vec<u8> {
    let inner = b"1 0 << /Type /Annot /AA << /O << /S /URI /URI (https://exemplo.invalid) >> >> >>";
    let flate = compress_to_vec_zlib(inner, 6);
    let hex: String = flate.iter().map(|b| format!("{b:02x}")).collect::<String>() + ">";
    let mut objects = page_objects("Documento ficticio");
    objects.push(stream_object(
        "/Type /ObjStm /N 1 /First 4 /Filter [/ASCIIHexDecode /FlateDecode]",
        hex.as_bytes(),
    ));
    pdf_from(&objects, "")
}

/// Fluxo que expande para `expanded` bytes de zeros (bomba de descompressão).
pub fn pdf_expanding(expanded: usize) -> Vec<u8> {
    let zeros = vec![0_u8; expanded];
    let mut objects = page_objects("Documento ficticio");
    objects.push(stream_object(
        "/Filter /FlateDecode",
        &compress_to_vec_zlib(&zeros, 6),
    ));
    pdf_from(&objects, "")
}

/// Fluxo declarado com filtro que o servidor não sabe decodificar.
pub fn pdf_unknown_filter() -> Vec<u8> {
    let mut objects = page_objects("Documento ficticio");
    objects.push(stream_object(
        "/Filter /LZWDecode",
        b"\x80\x0b\x60\x50\x22\x0c\x0c\x85\x01",
    ));
    pdf_from(&objects, "")
}

/// Fluxo declarado como compactado, mas com dados inválidos.
pub fn pdf_malformed_flate() -> Vec<u8> {
    let mut objects = page_objects("Documento ficticio");
    objects.push(stream_object(
        "/Filter /FlateDecode",
        b"isto nao e zlib valido",
    ));
    pdf_from(&objects, "")
}

/// Filtro informado por referência indireta: não é possível conferir com segurança.
pub fn pdf_indirect_filter() -> Vec<u8> {
    let mut objects = page_objects("Documento ficticio");
    objects.push(stream_object("/Filter 9 0 R", b"dados"));
    pdf_from(&objects, "")
}

/// PDF protegido por senha (dicionário de criptografia no trailer).
pub fn pdf_encrypted() -> Vec<u8> {
    let mut objects = page_objects("Documento ficticio");
    objects.push(b"<< /Filter /Standard /V 2 /R 3 /O <00> /U <00> /P -4 >>".to_vec());
    pdf_from(&objects, "/Encrypt 6 0 R")
}

/// Arquivo padrão de teste antivírus, montado em partes para não existir literal no código.
pub fn eicar() -> Vec<u8> {
    [
        "X5O!P%@AP[4\\PZX54(P^)7CC)7}$",
        "EICAR-STANDARD-ANTIVIRUS-",
        "TEST-FILE!$H+H*",
    ]
    .concat()
    .into_bytes()
}

/// PDF estruturalmente válido que carrega o arquivo de teste antivírus num fluxo.
pub fn pdf_with_eicar() -> Vec<u8> {
    let mut objects = page_objects("Documento ficticio");
    objects.push(stream_object("", &eicar()));
    pdf_from(&objects, "")
}

fn crc32(bytes: &[u8]) -> u32 {
    super::crc32(bytes)
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// PNG colorido real (decodificável por navegadores), com gradiente simples.
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 3 + 1) * height as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend_from_slice(&[
                (x * 255 / width.max(1)) as u8,
                (y * 255 / height.max(1)) as u8,
                160,
            ]);
        }
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &compress_to_vec_zlib(&raw, 6));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// JPEG estrutural mínimo (marcadores, quadro e dados codificados).
pub fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    out.extend_from_slice(&[0xff, 0xe0, 0x00, 0x10]);
    out.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    out.extend_from_slice(&[0xff, 0xc0, 0x00, 0x0b, 0x08]);
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
    out.extend_from_slice(&[0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00]);
    out.extend_from_slice(&[0x12, 0x34, 0xff, 0x00, 0x56]);
    out.extend_from_slice(&[0xff, 0xd9]);
    out
}

/// Página com marcação ativa disfarçada de PDF pelo nome.
pub fn html() -> Vec<u8> {
    b"<!DOCTYPE html><html><body>pagina ficticia</body></html>".to_vec()
}

/// Imagem vetorial (pode conter scripts) disfarçada de PNG pelo nome.
pub fn svg() -> Vec<u8> {
    b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec()
}

/// Executável fictício (apenas o cabeçalho).
pub fn executable() -> Vec<u8> {
    b"MZ\x90\x00\x03\x00\x00\x00programa ficticio".to_vec()
}

/// Corpo de fluxo de objetos com catálogo cuja ação de abertura executa JavaScript.
/// Devolve o corpo e o deslocamento do primeiro objeto (`/First`).
fn hidden_javascript_body() -> (Vec<u8>, usize) {
    let catalog = b"<< /Type /Catalog /Pages 2 0 R /OpenAction 7 0 R >>";
    let action = b"<< /S /JavaScript /JS (app.alert\\(1\\)) >>";
    let header = format!("1 0 7 {} ", catalog.len() + 1);
    let mut body = header.clone().into_bytes();
    body.extend_from_slice(catalog);
    body.push(b' ');
    body.extend_from_slice(action);
    (body, header.len())
}

/// Fluxo de objetos compactado com JavaScript, com o dicionário montado por `dictionary`
/// a partir de `/N 2 /First n /Filter /FlateDecode`. Serve para conferir que a inspeção
/// delimita o dicionário pela sintaxe, sem depender de palavras soltas nem de `/Type`.
pub fn pdf_hidden_object_stream(dictionary: impl Fn(&str) -> String) -> Vec<u8> {
    let (body, first) = hidden_javascript_body();
    let data = compress_to_vec_zlib(&body, 6);
    let mut object = format!(
        "{} >>\nstream\n",
        dictionary(&format!(
            "<< /Length {} /N 2 /First {first} /Filter /FlateDecode",
            data.len()
        ))
    )
    .into_bytes();
    object.extend_from_slice(&data);
    object.extend_from_slice(b"\nendstream");
    let mut objects = page_objects("Documento ficticio");
    objects.push(object);
    pdf_from(&objects, "")
}

/// Fluxo de objetos sem `/Type` com preditor PNG (filtro Sub em todas as linhas): sem
/// aplicar o preditor, os nomes ficam diferenciados e não aparecem nem depois de inflar.
pub fn pdf_predicted_object_stream() -> Vec<u8> {
    let (body, first) = hidden_javascript_body();
    let columns = 8;
    let mut predicted = Vec::new();
    for row in body.chunks(columns) {
        predicted.push(1);
        let mut previous = 0_u8;
        for byte in row {
            predicted.push(byte.wrapping_sub(previous));
            previous = *byte;
        }
        // Linha final completada com zeros, como faz um codificador PNG.
        for _ in row.len()..columns {
            predicted.push(0_u8.wrapping_sub(previous));
            previous = 0;
        }
    }
    let mut objects = page_objects("Documento ficticio");
    objects.push(stream_object(
        &format!(
            "/N 2 /First {first} /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns {columns} >>"
        ),
        &compress_to_vec_zlib(&predicted, 6),
    ));
    pdf_from(&objects, "")
}

/// Objetos de uma página simples, para testes que acrescentam objetos próprios.
pub fn page_objects_for_tests() -> Vec<Vec<u8>> {
    page_objects("Documento ficticio")
}

/// Entrada de uma tabela de referências em fluxo (`/Type /XRef`).
#[derive(Clone, Copy)]
pub enum XrefEntry {
    Free,
    /// Objeto no nível superior, no deslocamento informado.
    At(usize),
    /// Objeto comprimido: número do fluxo de objetos e índice dentro dele.
    In(u32, u32),
}

/// Acrescenta a tabela de referências em fluxo (objeto número `entries.len()`), o
/// `startxref` e o fim do arquivo. `entries[n]` descreve o objeto `n`.
pub fn finish_with_xref_stream(out: &mut Vec<u8>, mut entries: Vec<XrefEntry>) {
    let number = entries.len();
    let offset = out.len();
    entries.push(XrefEntry::At(offset));
    let mut data = Vec::with_capacity(entries.len() * 7);
    for entry in &entries {
        let (kind, second, third) = match *entry {
            XrefEntry::Free => (0_u8, 0_u32, 0_u16),
            XrefEntry::At(at) => (1, at as u32, 0),
            XrefEntry::In(stream, index) => (2, stream, index as u16),
        };
        data.push(kind);
        data.extend_from_slice(&second.to_be_bytes());
        data.extend_from_slice(&third.to_be_bytes());
    }
    // Preditor PNG "Up" por linha de 7 bytes, como fazem os geradores comuns.
    let mut predicted = Vec::with_capacity(data.len() + entries.len());
    let mut prior = [0_u8; 7];
    for row in data.chunks(7) {
        predicted.push(2);
        for (byte, up) in row.iter().zip(prior.iter_mut()) {
            predicted.push(byte.wrapping_sub(*up));
            *up = *byte;
        }
    }
    let data = compress_to_vec_zlib(&predicted, 6);
    out.extend_from_slice(
        format!(
            "{number} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Root 1 0 R /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 7 >> /Length {} >>\nstream\n",
            entries.len(),
            data.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(&data);
    out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{offset}\n%%EOF\n").as_bytes());
}

/// PDF com tabela de referências em fluxo. `top` são objetos do nível superior
/// (número e corpo); `packed` são objetos comprimidos (número, fluxo, índice).
pub fn pdf_xref_stream(top: &[(u32, Vec<u8>)], packed: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let count = top
        .iter()
        .map(|(n, _)| *n)
        .chain(packed.iter().map(|(n, _, _)| *n))
        .max()
        .unwrap_or(0) as usize
        + 1;
    let mut entries = vec![XrefEntry::Free; count];
    for (number, body) in top {
        entries[*number as usize] = XrefEntry::At(out.len());
        out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    for (number, stream, index) in packed {
        entries[*number as usize] = XrefEntry::In(*stream, *index);
    }
    finish_with_xref_stream(&mut out, entries);
    out
}

/// Corpo de fluxo de objetos: cabeçalho com números e deslocamentos e os objetos.
/// Devolve o corpo e o valor de `/First`.
pub fn object_stream_body(objects: &[(u32, &[u8])]) -> (Vec<u8>, usize) {
    let mut header = String::new();
    let mut offset = 0;
    for (number, body) in objects {
        header.push_str(&format!("{number} {offset} "));
        offset += body.len() + 1;
    }
    let mut out = header.clone().into_bytes();
    for (_, body) in objects {
        out.extend_from_slice(body);
        out.push(b' ');
    }
    (out, header.len())
}

/// PDF legítimo moderno: catálogo e páginas comprimidos num fluxo de objetos,
/// referidos por tabela de referências em fluxo.
pub fn pdf_modern(text: &str) -> Vec<u8> {
    let page = page_objects(text);
    let (body, first) = object_stream_body(&[(1, &page[0]), (2, &page[1]), (3, &page[2])]);
    let data = compress_to_vec_zlib(&body, 6);
    pdf_xref_stream(
        &[
            (4, page[3].clone()),
            (5, page[4].clone()),
            (
                6,
                stream_object(
                    &format!("/Type /ObjStm /N 3 /First {first} /Filter /FlateDecode"),
                    &data,
                ),
            ),
        ],
        &[(1, 6, 0), (2, 6, 1), (3, 6, 2)],
    )
}

/// Revisão da correção da issue 10 (B1a): um fluxo de objetos compactado com
/// JavaScript fica inteiro dentro dos dados brutos de outro fluxo (`carrier` completa
/// o dicionário desse fluxo, por exemplo imagem declarada). A tabela de referências
/// aponta o objeto 8 para dentro desses dados e os objetos 1 e 9 para o objeto 8.
pub fn pdf_object_inside_stream_data(carrier: &str) -> Vec<u8> {
    let catalog = b"<< /Type /Catalog /Pages 2 0 R /OpenAction 9 0 R >>";
    let action = b"<< /S /JavaScript /JS (app.alert\\(1\\)) >>";
    let (body, first) = object_stream_body(&[(1, catalog), (9, action)]);
    let packed = compress_to_vec_zlib(&body, 6);
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut entries = vec![XrefEntry::Free; 10];
    let page = page_objects("Documento ficticio");
    for (index, body) in page.iter().enumerate().skip(1) {
        entries[index + 1] = XrefEntry::At(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let mut inner = format!(
        "8 0 obj\n<< /Type /ObjStm /N 2 /First {first} /Filter /FlateDecode /Length {} >>\nstream\n",
        packed.len()
    )
    .into_bytes();
    inner.extend_from_slice(&packed);
    entries[6] = XrefEntry::At(out.len());
    out.extend_from_slice(
        format!("6 0 obj\n<< /Length {} {carrier} >>\nstream\n", inner.len()).as_bytes(),
    );
    entries[8] = XrefEntry::At(out.len());
    out.extend_from_slice(&inner);
    // O `endstream` termina os dois fluxos ao mesmo tempo.
    out.extend_from_slice(b"\nendstream\nendobj\n");
    entries[1] = XrefEntry::In(8, 0);
    entries[9] = XrefEntry::In(8, 1);
    finish_with_xref_stream(&mut out, entries);
    out
}

fn ascii85_encode(bytes: &[u8]) -> Vec<u8> {
    assert!(bytes.len().is_multiple_of(4), "grupos completos");
    let mut out = Vec::new();
    for group in bytes.chunks(4) {
        let mut value = u32::from_be_bytes([group[0], group[1], group[2], group[3]]);
        let mut digits = [0_u8; 5];
        for digit in digits.iter_mut().rev() {
            *digit = (value % 85) as u8 + b'!';
            value /= 85;
        }
        out.extend_from_slice(&digits);
    }
    out
}

/// Forma de esconder o restante do fluxo em [`pdf_indirect_length_tail`].
#[derive(Clone, Copy, Debug)]
pub enum HiddenTail {
    Ascii85InComment,
    AsciiHexInComment,
    AsciiHexInString,
}

/// Revisão da correção da issue 10 (B1b): `/Length` indireto cobre dados além do
/// primeiro `endstream`. Até ali, o fluxo de objetos tem só um prefixo inofensivo;
/// o restante (ação de página com JavaScript) fica depois, num comentário ou numa
/// cadeia que termina no `endstream` verdadeiro. Um leitor que usa o comprimento lê
/// tudo como um só fluxo.
pub fn pdf_indirect_length_tail(tail: HiddenTail) -> Vec<u8> {
    let page = page_objects("Documento ficticio");
    // Página com ação JavaScript ao abrir, dividida numa cadeia `/T (...)`.
    let mut prefix = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /T (".to_vec();
    let rest = b") /AA << /O << /S /JavaScript /JS (app.alert\\(1\\)) >> >> >>";
    // O leitor decodifica também `endstream` e o separador (8 bytes em ASCII85, 2 em
    // hexadecimal), que ficam dentro da cadeia `/T`.
    // Cabeçalho do fluxo de objetos com um único objeto (3) no deslocamento 0.
    let mut header = b"3 0 ".to_vec();
    let first = header.len();
    while !(header.len() + prefix.len()).is_multiple_of(4) {
        prefix.insert(prefix.len() - 1, b' ');
    }
    header.extend_from_slice(&prefix);
    let visible = header;
    let (head, hidden) = match tail {
        HiddenTail::Ascii85InComment => {
            let mut rest = rest.to_vec();
            while !rest.len().is_multiple_of(4) {
                rest.push(b' ');
            }
            let mut hidden = b"\nendstream\n%".to_vec();
            hidden.extend_from_slice(&ascii85_encode(&rest));
            hidden.extend_from_slice(b"~> ");
            (ascii85_encode(&visible), hidden)
        }
        HiddenTail::AsciiHexInComment | HiddenTail::AsciiHexInString => {
            let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let open = match tail {
                HiddenTail::AsciiHexInString => "(",
                _ => "%",
            };
            let hidden = format!("\nendstream\n{open}{}> ", hex(rest)).into_bytes();
            (hex(&visible).into_bytes(), hidden)
        }
    };
    let filter = match tail {
        HiddenTail::Ascii85InComment => "/ASCII85Decode",
        _ => "/ASCIIHexDecode",
    };
    let close: &[u8] = match tail {
        HiddenTail::AsciiHexInString => b"endstream)\nendobj\n",
        _ => b"endstream\nendobj\n",
    };
    let mut data = head.clone();
    data.extend_from_slice(&hidden);
    let mut object =
        format!("<< /Type /ObjStm /N 1 /First {first} /Filter {filter} /Length 7 0 R >>\nstream\n")
            .into_bytes();
    object.extend_from_slice(&data);
    // O corpo termina no `endstream` verdadeiro; `pdf_xref_stream` acrescenta `endobj`.
    object.extend_from_slice(&close[..close.len() - "\nendobj\n".len()]);
    pdf_xref_stream(
        &[
            (1, page[0].clone()),
            (2, page[1].clone()),
            (4, page[3].clone()),
            (5, page[4].clone()),
            (6, object),
            (7, data.len().to_string().into_bytes()),
        ],
        &[(3, 6, 0)],
    )
}

/// Forma de esconder cabeçalhos de objeto em [`pdf_reconstruction`] (revisão 010-fix2,
/// B1): só a reconstrução da tabela de referências por expressão regular os enxerga.
#[derive(Clone, Copy, Debug)]
pub enum Hidden {
    /// `%.3 0 obj ...` em comentário dentro do dicionário de imagem; arquivo sem tabela.
    Comment,
    /// `/Nota (.3 0 obj ... %)` em cadeia; arquivo sem tabela.
    String,
    /// `/Nota (.endobj.3 0 obj ... %)` em cadeia; arquivo sem tabela.
    EndobjInString,
    /// Comentário, com tabela de referências válida e `%startxref 1` antes de `%%EOF`,
    /// que desvia a busca de `startxref` de trás para frente para uma tabela inexistente.
    FalseStartxref,
}

/// Construção B1 da revisão 010-fix2 (dados fictícios): fluxo de objetos com catálogo,
/// `/OpenAction` e JavaScript escondido nos dados de uma imagem, e tabela em fluxo
/// escondida nos dados de outra imagem.
pub fn pdf_reconstruction(hidden: Hidden) -> Vec<u8> {
    let catalog = b"<< /Type /Catalog /Pages 6 0 R /OpenAction 5 0 R >>";
    let action = b"<< /S /JavaScript /JS (app.alert\\(1\\)) >>";
    let (body, first) = object_stream_body(&[(4, catalog), (5, action)]);
    let packed = compress_to_vec_zlib(&body, 9);
    let mut rows = Vec::new();
    for number in 0..9_u32 {
        match number {
            4 => rows.extend_from_slice(&[2, 0, 0, 0, 3, 0]),
            5 => rows.extend_from_slice(&[2, 0, 0, 0, 3, 1]),
            _ => rows.extend_from_slice(&[0, 0, 0, 0, 0, 0]),
        }
    }
    let hide = |header: String| -> String {
        match hidden {
            Hidden::Comment | Hidden::FalseStartxref => format!("\n%.{header}\n"),
            Hidden::String => format!(" /Nota (.{header} %)\n"),
            Hidden::EndobjInString => format!(" /Nota (.endobj.{header} %)\n"),
        }
    };
    let image = |number: u32, width: usize, filter: &str, header: String, data: &[u8]| {
        let mut out = format!(
            "{number} 0 obj\n<< /Type /XObject /Subtype /Image /Width {width} /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 {filter}/Length {}{}>>\nstream\n",
            data.len(),
            hide(header)
        )
        .into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out
    };
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    offsets.push((1, out.len()));
    out.extend_from_slice(&image(
        1,
        packed.len(),
        "/Filter /FlateDecode ",
        format!(
            "3 0 obj << /Type /ObjStm /N 2 /First {first} /Filter /FlateDecode /Length {}",
            packed.len()
        ),
        &packed,
    ));
    offsets.push((2, out.len()));
    out.extend_from_slice(&image(
        2,
        rows.len(),
        "",
        format!(
            "8 0 obj << /Type /XRef /Size 9 /W [1 4 1] /Root 4 0 R /Length {}",
            rows.len()
        ),
        &rows,
    ));
    offsets.push((6, out.len()));
    out.extend_from_slice(b"6 0 obj << /Type /Pages /Kids [7 0 R] /Count 1 >> endobj\n");
    offsets.push((7, out.len()));
    out.extend_from_slice(
        b"7 0 obj << /Type /Page /Parent 6 0 R /MediaBox [0 0 200 200] >> endobj\n",
    );
    if let Hidden::FalseStartxref = hidden {
        offsets.push((9, out.len()));
        out.extend_from_slice(b"9 0 obj << /Type /Catalog /Pages 6 0 R >> endobj\n");
        let xref = out.len();
        out.extend_from_slice(b"xref\n0 10\n0000000000 65535 f \n");
        for number in 1..10 {
            match offsets.iter().find(|(n, _)| *n == number) {
                Some((_, at)) => out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes()),
                None => out.extend_from_slice(b"0000000000 00000 f \n"),
            }
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size 10 /Root 9 0 R >>\nstartxref\n{xref}\n%startxref 1\n")
                .as_bytes(),
        );
    }
    out.extend_from_slice(b"%%EOF\n");
    out
}

/// PDF de uma página sem tabela de referências nem `startxref`: todo leitor precisa
/// reconstruir a tabela.
pub fn pdf_without_xref(text: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    for (index, body) in page_objects(text).iter().enumerate() {
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    out.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
    out
}

/// Gerador cujo estilo é imitado em [`pdf_generator_style`] (arquivos fictícios montados
/// em memória com a forma conhecida da saída de cada programa; não são arquivos reais).
#[derive(Clone, Copy, Debug)]
pub enum Generator {
    /// Apple Quartz (macOS, iOS): `/Length` indireto definido depois do fluxo, `/Info`
    /// com produtor e `/ID`.
    Quartz,
    /// LibreOffice: `/Length` indireto, `/OpenAction` de navegação (`/XYZ`), `/Lang` e
    /// `/ViewerPreferences`.
    LibreOffice,
    /// cairo 1.18: `/Length` indireto, catálogo e páginas num fluxo de objetos e tabela
    /// de referências em fluxo.
    Cairo,
    /// Ghostscript: `/Length` indireto e metadados XMP no catálogo.
    Ghostscript,
}

/// PDF fictício de uma página no estilo do gerador.
pub fn pdf_generator_style(generator: Generator, text: &str) -> Vec<u8> {
    let content = format!("BT /F1 18 Tf 72 760 Td ({}) Tj ET", escape(text));
    let data = compress_to_vec_zlib(content.as_bytes(), 6);
    let mut stream = b"<< /Length 5 0 R /Filter /FlateDecode >>\nstream\n".to_vec();
    stream.extend_from_slice(&data);
    stream.extend_from_slice(b"\nendstream");
    let page = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] /Contents 4 0 R /Resources << /Font << /F1 6 0 R >> /ProcSet [/PDF /Text] >> >>".to_vec();
    let font = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
        .to_vec();
    let length = data.len().to_string().into_bytes();
    let pages = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec();
    match generator {
        Generator::Quartz => pdf_from(
            &[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                pages,
                page,
                stream,
                length,
                font,
                b"<< /Producer (macOS Versao 15 \\(Quartz PDFContext\\)) /CreationDate (D:20260101120000Z00'00') >>".to_vec(),
            ],
            "/Info 7 0 R /ID [<0011223344556677> <0011223344556677>]",
        ),
        Generator::LibreOffice => pdf_from(
            &[
                b"<< /Type /Catalog /Pages 2 0 R /OpenAction [3 0 R /XYZ null null 0] /Lang (pt-BR) /ViewerPreferences << /DisplayDocTitle true >> >>".to_vec(),
                pages,
                page,
                stream,
                length,
                font,
                b"<< /Creator (Writer) /Producer (LibreOffice 25.2) >>".to_vec(),
            ],
            "/Info 7 0 R",
        ),
        Generator::Ghostscript => {
            let xmp = b"<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?><x:xmpmeta xmlns:x='adobe:ns:meta/'></x:xmpmeta><?xpacket end='w'?>";
            pdf_from(
                &[
                    b"<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R >>".to_vec(),
                    pages,
                    page,
                    stream,
                    length,
                    font,
                    stream_object("/Type /Metadata /Subtype /XML", xmp),
                ],
                "",
            )
        }
        Generator::Cairo => {
            let catalog = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
            let (body, first) = object_stream_body(&[(1, &catalog), (2, &pages), (3, &page)]);
            let packed = compress_to_vec_zlib(&body, 6);
            let mut objects = b"<< /Type /ObjStm /N 3 /First ".to_vec();
            objects.extend_from_slice(
                format!("{first} /Filter /FlateDecode /Length 8 0 R >>\nstream\n").as_bytes(),
            );
            objects.extend_from_slice(&packed);
            objects.extend_from_slice(b"\nendstream");
            pdf_xref_stream(
                &[
                    (4, stream),
                    (5, length),
                    (6, font),
                    (7, objects),
                    (8, packed.len().to_string().into_bytes()),
                ],
                &[(1, 7, 0), (2, 7, 1), (3, 7, 2)],
            )
        }
    }
}

/// Construção hostil da revisão 010-fix2 (I1): muitas tabelas vazias e muitos
/// `startxref` apontando para a última, sem custo para montar e caras para conferir.
pub fn pdf_many_tables(tables: usize, pointers: usize) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut last = 0;
    for _ in 0..tables {
        last = out.len();
        out.extend_from_slice(b"xref trailer<<>>\n");
    }
    for _ in 0..pointers {
        out.extend_from_slice(format!("startxref {last}\n").as_bytes());
    }
    out.extend_from_slice(b"%%EOF\n");
    out
}

/// Construção hostil da revisão 010-fix2 (I1): `trailer` com muitas chaves distintas.
pub fn pdf_huge_trailer(keys: usize) -> Vec<u8> {
    let mut objects = page_objects("Documento ficticio");
    objects.truncate(5);
    let mut extra = String::with_capacity(keys * 12);
    for key in 0..keys {
        extra.push_str(&format!("/k{key:07} 0 "));
    }
    pdf_from(&objects, &extra)
}

/// Árvore de páginas com a quantidade informada de páginas (todas iguais).
pub fn pdf_pages(count: usize) -> Vec<u8> {
    let page = page_objects("Documento ficticio");
    let kids: String = (0..count).map(|i| format!("{} 0 R ", i + 5)).collect();
    let mut objects = vec![
        page[0].clone(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").into_bytes(),
        page[3].clone(),
        page[4].clone(),
    ];
    for _ in 0..count {
        objects.push(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 3 0 R /Resources << /Font << /F1 4 0 R >> >> >>"
                .to_vec(),
        );
    }
    pdf_from(&objects, "")
}
