//! Qualidade, advertências e ações corretivas (issue 29; OP15 adaptada; decisão 0027,
//! pendente de confirmação).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - não conformidade (NC) da obra: requisito, constatação, responsável, prazo, correção e
//!   aceite. Só encerra com evidência da correção do ciclo atual e aceite de quem confere,
//!   distinto do responsável, de quem informou a correção e de quem anexou a evidência dela;
//!   encerrada é definitiva. Prazo vencido só é destacado: nenhum efeito financeiro;
//! - advertência (notificação contratual) com fatos, documentos e fotos, em revisões
//!   numeradas. Emitida é definitiva: alterar abre nova revisão com motivo, e a anterior e
//!   seus comprovantes de envio continuam consultáveis;
//! - nenhuma multa, desconto ou sanção é calculada ou sugerida; as referências a serviço,
//!   projeto, diário e contrato são só informativas.
use crate::CivilDate;

/// Versão das regras gravada na auditoria e na ficha.
/// Versão 2 (revisão 029, M4): resumo da advertência com cada campo precedido do tamanho.
pub const RULESET: &str = "C360-QUALIDADE-2";
/// Limites (repetidos no banco).
pub const REQUIREMENT: (usize, usize) = (10, 1000);
pub const FINDING: (usize, usize) = (10, 2000);
pub const CORRECTION: (usize, usize) = (10, 2000);
pub const REASON: (usize, usize) = (10, 1000);
pub const FACTS: (usize, usize) = (20, 4000);
pub const RESPONSE: (usize, usize) = (10, 2000);
pub const SUBJECT: (usize, usize) = (5, 160);
pub const CAPTION: (usize, usize) = (3, 200);
pub const MAX_EVIDENCE: usize = 20;
pub const MAX_ATTACHMENTS: usize = 20;
pub const MAX_REVISIONS: i32 = 99;
pub const MAX_ATTEMPTS: i32 = 20;
pub const MAX_RESPONSES: i32 = 50;
/// Prazo máximo de uma NC a partir de hoje, em dias.
pub const MAX_DUE_DAYS: i64 = 730;
/// Prazo que aparece como próximo na lista, em dias.
pub const SOON_DAYS: i64 = 3;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum QualityError {
    #[error("{0}: escreva de {1} a {2} caracteres.")]
    Text(&'static str, usize, usize),
    #[error("Informe o prazo da correção: uma data de hoje até {0} dias à frente.")]
    Due(i64),
    #[error(
        "A não conformidade só encerra com ao menos uma evidência da correção informada agora. Peça a quem corrige que anexe a foto ou o documento da correção."
    )]
    NoEvidence,
    #[error(
        "Quem é responsável pela correção, informou a correção, anexou evidência dela ou enviou o arquivo dela em Documentos não dá o aceite. Outra pessoa com Conferir medição na obra encerra."
    )]
    Segregation,
    /// Limite por ciclo e tipo (revisão 029, M3 e I6), com a saída.
    #[error(
        "Este ciclo já tem 20 evidências deste tipo, o limite. As anexadas continuam valendo: siga com a correção ou com a conferência; a devolução abre novo ciclo, que aceita outras 20. Para registrar outros fatos da constatação, abra outra não conformidade."
    )]
    TooManyEvidence,
    /// O mesmo arquivo uma vez por NC (revisão 029, I5).
    #[error(
        "Este arquivo já é evidência desta não conformidade e cada arquivo entra uma vez. Para mostrar a correção, envie em Documentos a foto ou o documento feito depois da correção e anexe esse arquivo."
    )]
    EvidenceRepeated,
    #[error("A revisão da advertência aceita até 20 anexos.")]
    TooManyAttachments,
}

macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal, $label:literal;)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $name { $($variant,)+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text,)+ }
            }
            pub const fn label(self) -> &'static str {
                match self { $(Self::$variant => $label,)+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == value)
            }
        }
    };
}

choice!(
    /// Situação da não conformidade.
    NcState {
        Open = "open", "Aberta";
        CorrectionInformed = "correction_informed", "Correção informada";
        Closed = "closed", "Encerrada";
    }
);
choice!(
    /// Evidência da constatação ou da correção.
    EvidenceKind {
        Finding = "finding", "Constatação";
        Correction = "correction", "Correção";
    }
);
choice!(
    /// Situação da revisão da advertência.
    WarningState {
        Draft = "draft", "Rascunho";
        Issued = "issued", "Emitida";
    }
);
choice!(
    /// Situação de um envio, lida da fila de comunicações.
    SendState {
        Pending = "pending", "Aguardando entrega";
        Delivered = "delivered", "Entregue";
        Failed = "failed", "Falha de comunicação";
    }
);

/// Texto livre sem controles (quebra de linha só quando `multiline`), com quantidade de
/// caracteres no intervalo.
pub fn text(
    field: &'static str,
    value: &str,
    (min, max): (usize, usize),
    multiline: bool,
) -> Result<String, QualityError> {
    let value = value.replace("\r\n", "\n");
    let value = value.trim();
    let count = value.chars().count();
    let bad = value
        .chars()
        .any(|c| c.is_control() && !(multiline && c == '\n'));
    if !(min..=max).contains(&count) || bad {
        return Err(QualityError::Text(field, min, max));
    }
    Ok(value.to_owned())
}

/// Prazo de correção: de hoje até `MAX_DUE_DAYS` à frente.
pub fn due(date: CivilDate, today: CivilDate) -> Result<CivilDate, QualityError> {
    let days = (date.as_naive_date() - today.as_naive_date()).num_days();
    if (0..=MAX_DUE_DAYS).contains(&days) {
        Ok(date)
    } else {
        Err(QualityError::Due(MAX_DUE_DAYS))
    }
}

/// Destaque da lista: só informa, sem efeito financeiro nem sanção.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Attention {
    Overdue(i64),
    Soon(i64),
    OnTime,
    Done,
}

pub fn attention(state: NcState, due: CivilDate, today: CivilDate) -> Attention {
    if state == NcState::Closed {
        return Attention::Done;
    }
    let days = (due.as_naive_date() - today.as_naive_date()).num_days();
    if days < 0 {
        Attention::Overdue(-days)
    } else if days <= SOON_DAYS {
        Attention::Soon(days)
    } else {
        Attention::OnTime
    }
}

impl Attention {
    pub fn label(self) -> String {
        match self {
            Self::Overdue(1) => "Prazo vencido há 1 dia".into(),
            Self::Overdue(d) => format!("Prazo vencido há {d} dias"),
            Self::Soon(0) => "Prazo vence hoje".into(),
            Self::Soon(1) => "Prazo vence amanhã".into(),
            Self::Soon(d) => format!("Prazo vence em {d} dias"),
            Self::OnTime => "No prazo".into(),
            Self::Done => "Encerrada".into(),
        }
    }
    pub const fn urgent(self) -> bool {
        matches!(self, Self::Overdue(_) | Self::Soon(_))
    }
}

/// Quem participou da correção do ciclo atual.
#[derive(Clone, Debug, Default)]
pub struct Closing<'a, T: PartialEq> {
    pub acceptor: T,
    pub responsible: T,
    pub corrector: Option<T>,
    /// Autores das evidências de correção do ciclo atual.
    pub evidence_authors: &'a [T],
}

/// Encerrar: evidência da correção do ciclo e aceite segregado.
pub fn closing<T: PartialEq>(c: &Closing<'_, T>) -> Result<(), QualityError> {
    if c.evidence_authors.is_empty() {
        return Err(QualityError::NoEvidence);
    }
    if c.acceptor == c.responsible
        || c.corrector.as_ref() == Some(&c.acceptor)
        || c.evidence_authors.contains(&c.acceptor)
    {
        return Err(QualityError::Segregation);
    }
    Ok(())
}

/// Texto da falha de entrega mostrado a quem gere o contrato.
pub fn failure_label(code: &str) -> &'static str {
    match code {
        "recipient_missing" => {
            "O destinatário perdeu o vínculo com o contrato ou com a empresa antes da entrega."
        }
        "rejected" => "A comunicação foi recusada pelo destino.",
        "superseded" => {
            "Outra revisão da advertência foi emitida antes da entrega; esta não é entregue para não chegar depois da mais nova."
        }
        _ => "O serviço de comunicação estava indisponível e as tentativas se esgotaram.",
    }
}

/// Cópia da imagem sem metadados: lista do que pode ficar (revisão 029-fix, m-4). No JPEG,
/// ficam JFIF (APP0), perfil de cor ICC (APP2), Adobe (APP14), tabelas de quantização e de
/// Huffman, quadro (SOFn), intervalo de reinício e a varredura até o fim; tudo o mais sai,
/// inclusive EXIF e XMP (APP1), JUMBF e C2PA (APP11), APP13 e comentários. Bytes de
/// enchimento e marcadores isolados antes da varredura são pulados, como na validação do
/// envio. No PNG, ficam só os blocos críticos e os de cor e densidade (`PLTE`, `tRNS`,
/// `gAMA`, `cHRM`, `sRGB`, `iCCP`, `pHYs`); saem `eXIf`, texto, `caBX` e blocos privados.
/// A imagem em si fica intacta. Arquivo que não se deixa percorrer devolve `None` (não é
/// servido). PDF não passa por aqui.
pub fn without_location(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        jpeg_kept(bytes)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png_kept(bytes)
    } else {
        None
    }
}

fn jpeg_segment_kept(marker: u8, body: &[u8]) -> bool {
    match marker {
        0xe0 => body.starts_with(b"JFIF\0"),
        0xe2 => body.starts_with(b"ICC_PROFILE\0"),
        0xee => body.starts_with(b"Adobe"),
        // DQT, DHT, DAC, DRI e quadros SOFn.
        0xdb | 0xc4 | 0xcc | 0xdd | 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => true,
        _ => false,
    }
}

fn jpeg_kept(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..2]);
    let mut at = 2usize;
    for _ in 0..4096 {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        // Enchimento: vários 0xFF antes do marcador.
        while bytes.get(at + 1) == Some(&0xff) {
            at += 1;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            0xda => {
                out.extend_from_slice(bytes.get(at..)?);
                return Some(out);
            }
            0xd9 | 0x00 | 0xd8 => return None,
            0x01 | 0xd0..=0xd7 => {
                at += 2;
                continue;
            }
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes([
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]));
        if length < 2 {
            return None;
        }
        let end = at.checked_add(2)?.checked_add(length)?;
        let segment = bytes.get(at..end)?;
        if jpeg_segment_kept(marker, &segment[4..]) {
            out.extend_from_slice(segment);
        }
        at = end;
    }
    None
}

fn png_kept(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = bytes[..8].to_vec();
    let mut at = 8usize;
    for _ in 0..100_000 {
        let length = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind: [u8; 4] = bytes.get(at + 4..at + 8)?.try_into().ok()?;
        let end = at.checked_add(12)?.checked_add(length)?;
        let chunk = bytes.get(at..end)?;
        if matches!(
            &kind,
            b"IHDR"
                | b"PLTE"
                | b"IDAT"
                | b"IEND"
                | b"tRNS"
                | b"gAMA"
                | b"cHRM"
                | b"sRGB"
                | b"iCCP"
                | b"pHYs"
        ) {
            out.extend_from_slice(chunk);
        }
        if &kind == b"IEND" {
            return Some(out);
        }
        at = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field_diary::{FileCoordinate, file_coordinate, samples};
    use std::str::FromStr;

    fn d(v: &str) -> CivilDate {
        CivilDate::from_str(v).unwrap()
    }

    #[test]
    fn texts_are_bounded_and_single_line_when_asked() {
        assert_eq!(
            text("Requisito", "  Concreto fck 30  ", REQUIREMENT, false).unwrap(),
            "Concreto fck 30"
        );
        assert_eq!(
            text("Requisito", "curto", REQUIREMENT, false),
            Err(QualityError::Text("Requisito", 10, 1000))
        );
        assert!(text("Fatos", "linha um com fatos\nlinha dois", FACTS, true).is_ok());
        assert!(
            text(
                "Requisito",
                "linha um longa\nlinha dois",
                REQUIREMENT,
                false
            )
            .is_err()
        );
        assert!(text("Fatos", "texto com\u{7} controle e mais", FACTS, true).is_err());
        let message = QualityError::Text("Requisito", 10, 1000).to_string();
        assert!(!message.contains('\u{2014}') && !message.contains('\u{2013}'));
    }

    #[test]
    fn due_date_is_from_today_up_to_the_limit() {
        let today = d("2026-03-10");
        assert!(due(d("2026-03-10"), today).is_ok());
        assert!(due(d("2028-03-09"), today).is_ok());
        assert_eq!(due(d("2026-03-09"), today), Err(QualityError::Due(730)));
        assert!(due(d("2028-03-10"), today).is_err());
    }

    #[test]
    fn attention_only_informs_the_deadline() {
        let today = d("2026-03-10");
        assert_eq!(
            attention(NcState::Open, d("2026-03-08"), today),
            Attention::Overdue(2)
        );
        assert_eq!(
            attention(NcState::Open, d("2026-03-08"), today).label(),
            "Prazo vencido há 2 dias"
        );
        assert_eq!(
            attention(NcState::CorrectionInformed, d("2026-03-11"), today).label(),
            "Prazo vence amanhã"
        );
        assert_eq!(
            attention(NcState::Open, d("2026-04-11"), today),
            Attention::OnTime
        );
        assert_eq!(
            attention(NcState::Closed, d("2026-01-01"), today),
            Attention::Done
        );
        assert!(!Attention::Done.urgent() && Attention::Soon(0).urgent());
    }

    #[test]
    fn closing_needs_evidence_and_a_segregated_acceptor() {
        let base = Closing {
            acceptor: 4,
            responsible: 1,
            corrector: Some(2),
            evidence_authors: &[2, 3],
        };
        assert!(closing(&base).is_ok());
        assert_eq!(
            closing(&Closing {
                evidence_authors: &[],
                ..base.clone()
            }),
            Err(QualityError::NoEvidence)
        );
        for acceptor in [1, 2, 3] {
            assert_eq!(
                closing(&Closing {
                    acceptor,
                    ..base.clone()
                }),
                Err(QualityError::Segregation),
                "{acceptor}"
            );
        }
    }

    #[test]
    fn served_images_lose_the_location_but_keep_the_picture() {
        let jpeg = samples::jpeg_with_exif(&samples::sea());
        assert!(matches!(file_coordinate(&jpeg), FileCoordinate::Found(_)));
        let clean = without_location(&jpeg).unwrap();
        assert_eq!(file_coordinate(&clean), FileCoordinate::Absent);
        assert!(clean.len() < jpeg.len() && clean.ends_with(&[0xff, 0xd9]));
        let xmp = samples::jpeg_with_xmp();
        assert_eq!(file_coordinate(&xmp), FileCoordinate::Unreadable);
        assert_eq!(
            file_coordinate(&without_location(&xmp).unwrap()),
            FileCoordinate::Absent
        );
        let png = crate::documents::samples::png(4, 4);
        assert_eq!(without_location(&png).unwrap(), png);
        // PNG com bloco eXIf logo depois do cabeçalho: o bloco sai, o resto fica.
        let tiff = samples::sea();
        let mut tagged = png[..33].to_vec();
        tagged.extend_from_slice(&u32::try_from(tiff.len()).unwrap().to_be_bytes());
        tagged.extend_from_slice(b"eXIf");
        tagged.extend_from_slice(&tiff);
        tagged.extend_from_slice(&[0, 0, 0, 0]);
        tagged.extend_from_slice(&png[33..]);
        assert!(matches!(file_coordinate(&tagged), FileCoordinate::Found(_)));
        assert_eq!(without_location(&tagged).unwrap(), png);
        assert!(without_location(b"%PDF-1.7").is_none());
        assert!(without_location(&jpeg[..20]).is_none());
    }

    /// Segmento JPEG fictício com marcador e corpo.
    fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0xff, marker];
        out.extend_from_slice(&u16::try_from(body.len() + 2).unwrap().to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    /// Revisão 029-fix, m-4: lista do que pode ficar, com JUMBF/C2PA (APP11), comentário,
    /// APP2 que não é perfil de cor, enchimento e marcador isolado, em arquivos fictícios.
    #[test]
    fn metadata_outside_the_allowlist_is_removed() {
        let jpeg = samples::jpeg_with_exif(&samples::sea());
        let clean = without_location(&jpeg).unwrap();
        let mut dirty = jpeg[..2].to_vec();
        dirty.extend(segment(0xeb, b"JP\0\x01jumb c2pa stds.exif GPS ficticio"));
        dirty.extend(segment(0xfe, b"comentario ficticio com local"));
        dirty.extend(segment(0xe2, b"MPF\0 dados ficticios"));
        dirty.extend(segment(0xe2, b"ICC_PROFILE\0perfil"));
        dirty.extend([0xff, 0xff, 0xff]);
        dirty.extend([0xff, 0xd0]);
        dirty.extend_from_slice(&jpeg[2..]);
        let out = without_location(&dirty).unwrap();
        let mut expected = jpeg[..2].to_vec();
        expected.extend(segment(0xe2, b"ICC_PROFILE\0perfil"));
        expected.extend_from_slice(&clean[2..]);
        assert_eq!(out, expected);
        for needle in [&b"c2pa"[..], b"comentario", b"MPF\0"] {
            assert!(!out.windows(needle.len()).any(|w| w == needle));
        }
        // Enchimento seguido de APP1: o APP1 sai inteiro, não é copiado como corpo.
        let mut padded = jpeg[..2].to_vec();
        padded.extend([0xff, 0xff]);
        padded.extend_from_slice(&jpeg[2..]);
        assert_eq!(without_location(&padded).unwrap(), clean);

        let png = crate::documents::samples::png(4, 4);
        let chunk = |kind: &[u8; 4], body: &[u8]| {
            let mut c = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
            c.extend_from_slice(kind);
            c.extend_from_slice(body);
            c.extend_from_slice(&[0, 0, 0, 0]);
            c
        };
        let mut tagged = png[..33].to_vec();
        tagged.extend(chunk(b"caBX", b"manifesto c2pa ficticio"));
        tagged.extend(chunk(b"prVt", b"bloco privado ficticio"));
        tagged.extend(chunk(b"pHYs", &[0, 0, 11, 19, 0, 0, 11, 19, 1]));
        tagged.extend_from_slice(&png[33..]);
        let mut kept = png[..33].to_vec();
        kept.extend(chunk(b"pHYs", &[0, 0, 11, 19, 0, 0, 11, 19, 1]));
        kept.extend_from_slice(&png[33..]);
        assert_eq!(without_location(&tagged).unwrap(), kept);
    }
}
