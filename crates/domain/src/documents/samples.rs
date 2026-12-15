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
