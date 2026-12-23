//! Cópia segura de PDF: regravação canônica por lista de permissão (decisão 0007).
//!
//! O arquivo enviado é lido por um leitor completo ([`lopdf`]), que resolve referências,
//! comprimento indireto, fluxos de objetos e tabelas em fluxo. A partir do catálogo
//! (`/Root`), só a árvore de páginas é percorrida, e cada objeto alcançado é copiado
//! segundo o papel que tem na exibição da página. Chave ou tipo fora da lista abaixo não
//! é copiado; nada é procurado para ser retirado. A cópia é escrita do zero: cabeçalho,
//! objetos numerados em sequência, uma única tabela de referências clássica, `/Length`
//! direto e nenhum comentário além do cabeçalho e de `%%EOF`.
//!
//! Lista de permissão (e por quê):
//!
//! - Catálogo: só `/Type` e `/Pages`. A árvore de páginas é achatada num único nó, com
//!   `/MediaBox`, `/CropBox`, `/Rotate` e `/Resources` herdados copiados para cada página.
//! - Página: `/MediaBox`, `/CropBox`, `/Rotate`, `/Resources`, `/Contents` e `/Group`
//!   (transparência, que muda as cores exibidas).
//! - Recursos: `/Font`, `/XObject`, `/ExtGState`, `/ColorSpace`, `/Pattern`, `/Shading` e
//!   `/ProcSet`. Ficam de fora `/Properties` (conteúdo opcional) e qualquer outra chave.
//! - Fontes (inclusive Type 3 e CID), descritores e programas de fonte; imagens e
//!   formulários XObject (sem `/Ref`, que aponta outro arquivo, e sem `/OC`); estados
//!   gráficos, espaços de cor, padrões, sombreamentos e funções: só as chaves que a norma
//!   usa para desenhar, cada uma com o tipo de valor que a norma define ([`Kind`]):
//!   matriz só com seis números, retângulo com quatro, larguras só números, nomes só onde
//!   a norma pede nome e cadeia só onde pede texto. Valor de outro tipo não é copiado.
//!   `/FontMatrix`, `/FontBBox`, `/CharProcs` e `/Resources` de fonte só em fonte Type 3.
//! - Tudo o mais não é copiado: anotações (inclusive ligações e aparência de campos),
//!   `/AA`, `/OpenAction`, `/Names`, `/AcroForm`, `/XFA`, JavaScript, arquivos
//!   incorporados, mídia, 3D, `/Outlines`, metadados XMP, `/Info`, estrutura de
//!   acessibilidade e assinaturas digitais. A assinatura digital embutida no original
//!   não vale na cópia, cujos bytes são outros.
//!
//! Dados de fluxo: fluxo que não é imagem (conteúdo, fonte, função, perfil de cor) é
//! decodificado, com limite total de expansão, e gravado de novo com compactação
//! própria. Imagem sem filtro, só com `/FlateDecode` ou com um único filtro de imagem
//! (`DCT`, `JPX`, `CCITTFax`, `JBIG2`) é copiada como está; com outros filtros gerais é
//! decodificada e gravada de novo. Combinação de filtro geral com filtro de imagem e
//! dados externos (`/F`) tornam o arquivo impossível de copiar com segurança.
//!
//! Limites: orçamento de passos (cobrados também por byte copiado), cancelamento
//! cooperativo, limite de páginas, de objetos copiados, de bytes da cópia (conferido
//! durante a cópia e durante a escrita), de aninhamento e de expansão. A leitura do
//! arquivo pelo [`lopdf`] não tem limite total de memória nem é interrompível: no
//! servidor ela roda só no processo filho limitado de [`crate::sandbox`].
//!
//! A mesma regravação confere a cópia ([`conforms`]): a cópia lida pela leitura estrita
//! de [`crate::canonical`] e regravada tem de dar exatamente os mesmos bytes, sem o leitor
//! completo. A cópia recebida do filho que leu o original é conferida por um segundo
//! filho, novo e com os mesmos limites (revisões 010-fix4, I4, e 010-fix5, I4): o
//! servidor não monta o documento da cópia na própria memória.
#![forbid(unsafe_code)]
use canteiro_domain::documents::{
    MAX_EXPANDED_BYTES, MAX_PDF_STREAMS, MAX_SERVED_BYTES, Rejection, pdf,
};
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, Stream};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

/// Páginas copiadas no máximo.
pub const MAX_PAGES: usize = 10_000;
/// Objetos na cópia no máximo.
pub const MAX_OBJECTS: usize = 400_000;
/// Passos de cópia (objetos, chaves e itens visitados) no máximo.
pub const MAX_STEPS: u64 = 40_000_000;
/// Aninhamento de valores diretos e de referências resolvidas em linha.
const MAX_DEPTH: usize = 32;
/// Intervalo, em passos, entre consultas ao pedido de cancelamento.
const CANCEL_EVERY: u64 = 4_096;
/// Nome no máximo, em bytes (limite de implementação da norma, anexo C da ISO 32000-1).
pub const MAX_NAME: usize = 127;
/// Cadeia de texto no máximo, em bytes (mesmo anexo).
pub const MAX_TEXT: usize = 32_767;

// Conjuntos fechados onde a norma enumera os valores (revisão 010-fix4, m4). Valor fora
// do conjunto não é copiado.
const FONT_SUBTYPES: &[&[u8]] = &[
    b"Type0",
    b"Type1",
    b"MMType1",
    b"Type3",
    b"TrueType",
    b"CIDFontType0",
    b"CIDFontType2",
];
const FONT_PROGRAM_SUBTYPES: &[&[u8]] = &[b"Type1C", b"CIDFontType0C", b"OpenType"];
const BASE_ENCODINGS: &[&[u8]] = &[
    b"StandardEncoding",
    b"MacRomanEncoding",
    b"MacExpertEncoding",
    b"WinAnsiEncoding",
];
const FONT_STRETCHES: &[&[u8]] = &[
    b"UltraCondensed",
    b"ExtraCondensed",
    b"Condensed",
    b"SemiCondensed",
    b"Normal",
    b"SemiExpanded",
    b"Expanded",
    b"ExtraExpanded",
    b"UltraExpanded",
];
const INTENTS: &[&[u8]] = &[
    b"AbsoluteColorimetric",
    b"RelativeColorimetric",
    b"Saturation",
    b"Perceptual",
];
const BLEND_MODES: &[&[u8]] = &[
    b"Normal",
    b"Compatible",
    b"Multiply",
    b"Screen",
    b"Overlay",
    b"Darken",
    b"Lighten",
    b"ColorDodge",
    b"ColorBurn",
    b"HardLight",
    b"SoftLight",
    b"Difference",
    b"Exclusion",
    b"Hue",
    b"Saturation",
    b"Color",
    b"Luminosity",
];
/// Espaços de cor que podem aparecer só como nome.
const COLOR_SPACE_NAMES: &[&[u8]] = &[
    b"DeviceGray",
    b"DeviceRGB",
    b"DeviceCMYK",
    b"Pattern",
    b"G",
    b"RGB",
    b"CMYK",
];
/// Nomes aceitos onde o valor pode ser nome ou função (`/TR`, `/BG`, `/UCR`...).
const FUNCTION_NAMES: &[&[u8]] = &[b"Identity", b"Default"];

fn short(name: &[u8]) -> bool {
    name.len() <= MAX_NAME
}

/// Tipo de um valor simples, conforme a norma define para a chave. Cadeia só onde a
/// norma pede texto; matriz só de números, com tamanho fixo quando a norma fixa.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Kind {
    Number,
    Integer,
    Boolean,
    /// Nome com até [`MAX_NAME`] bytes.
    Name,
    /// Nome de um conjunto fechado da norma.
    OneOf(&'static [&'static [u8]]),
    /// Cadeia de bytes com até [`MAX_TEXT`] bytes (`/FontFamily`, `/CharSet`).
    Text,
    /// Cadeia de caracteres imprimíveis com até [`MAX_NAME`] bytes (`/Registry`,
    /// `/Ordering`).
    Printable,
    Numbers,
    Integers,
    Booleans,
    Names,
    /// `/BM`: modo de mistura ou lista de modos, do conjunto da norma.
    BlendModes,
    NumberOrNumbers,
    /// Seis números (`/Matrix`, `/FontMatrix`).
    Matrix,
    /// Quatro números (`/BBox`, `/FontBBox`).
    Rect,
    /// Nove números (`/Matrix` de espaço de cor calibrado).
    Matrix3,
    /// `/Differences`: inteiros e nomes.
    Differences,
    /// `/W` e `/W2` de fonte CID: números e listas de números.
    CidWidths,
    /// `/D` do estado gráfico: `[[números] número]`.
    Dash,
}

/// Papel de um valor na exibição da página: decide quais chaves são copiadas.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Role {
    /// Valor simples do tipo indicado; referências são resolvidas em linha. Valor de
    /// outro tipo não é copiado (revisão 010-fix3, I2).
    Value(Kind),
    Resources,
    /// Dicionário de nome para o papel indicado (fontes, imagens, estados...).
    Map(Inner),
    Content,
    Font,
    FontDescriptor,
    FontProgram,
    /// Fluxo de dados sem chaves próprias (`/ToUnicode`, `/CIDSet`, CMap...).
    Data,
    Encoding,
    CidSystemInfo,
    XObject,
    Image,
    Form,
    Group,
    ExtGState,
    SoftMask,
    ColorSpace,
    IccProfile,
    CalDictionary,
    DeviceNAttributes,
    Pattern,
    Shading,
    Function,
    /// Valor que pode ser nome ou função (`/TR` do estado gráfico).
    NameOrFunction,
    /// Lista de funções ou função única.
    Functions,
    /// `/Font [fonte tamanho]` do estado gráfico.
    FontSetting,
    /// `/DescendantFonts`: lista de fontes CID.
    FontList,
    /// `/Mask` de imagem: lista de inteiros ou imagem.
    Mask,
}

/// Papéis dos valores de um dicionário de nomes (`/Font << /F1 ... >>`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Inner {
    Font,
    XObject,
    ExtGState,
    ColorSpace,
    Pattern,
    Shading,
    Content,
}

impl Inner {
    fn role(self) -> Role {
        match self {
            Self::Font => Role::Font,
            Self::XObject => Role::XObject,
            Self::ExtGState => Role::ExtGState,
            Self::ColorSpace => Role::ColorSpace,
            Self::Pattern => Role::Pattern,
            Self::Shading => Role::Shading,
            Self::Content => Role::Content,
        }
    }
}

type Keys = &'static [(&'static [u8], Role)];
/// Filtros de um fluxo, na ordem de decodificação, e os parâmetros de cada um.
type Chain<'a> = (Vec<Vec<u8>>, Vec<Option<&'a Dictionary>>);

const RESOURCES: Keys = &[
    (b"Font", Role::Map(Inner::Font)),
    (b"XObject", Role::Map(Inner::XObject)),
    (b"ExtGState", Role::Map(Inner::ExtGState)),
    (b"ColorSpace", Role::Map(Inner::ColorSpace)),
    (b"Pattern", Role::Map(Inner::Pattern)),
    (b"Shading", Role::Map(Inner::Shading)),
    (b"ProcSet", Role::Value(Kind::Names)),
];
const FONT: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"Font"]))),
    (b"Subtype", Role::Value(Kind::OneOf(FONT_SUBTYPES))),
    (b"BaseFont", Role::Value(Kind::Name)),
    (b"FirstChar", Role::Value(Kind::Integer)),
    (b"LastChar", Role::Value(Kind::Integer)),
    (b"Widths", Role::Value(Kind::Numbers)),
    (b"FontDescriptor", Role::FontDescriptor),
    (b"Encoding", Role::Encoding),
    (b"ToUnicode", Role::Data),
    (b"DescendantFonts", Role::FontList),
    (b"CIDSystemInfo", Role::CidSystemInfo),
    (b"DW", Role::Value(Kind::Number)),
    (b"W", Role::Value(Kind::CidWidths)),
    (b"DW2", Role::Value(Kind::Numbers)),
    (b"W2", Role::Value(Kind::CidWidths)),
    (b"CIDToGIDMap", Role::Encoding),
];
/// Chaves que a norma usa só em fonte Type 3 (glifos desenhados por fluxos de conteúdo).
/// Em outras fontes não são copiadas: `/FontMatrix` em fonte Type 1 foi o vetor do
/// CVE-2024-4367 no pdf.js.
const FONT_TYPE3: Keys = &[
    (b"FontBBox", Role::Value(Kind::Rect)),
    (b"FontMatrix", Role::Value(Kind::Matrix)),
    (b"CharProcs", Role::Map(Inner::Content)),
    (b"Resources", Role::Resources),
];
const FONT_DESCRIPTOR: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"FontDescriptor"]))),
    (b"FontName", Role::Value(Kind::Name)),
    (b"FontFamily", Role::Value(Kind::Text)),
    (b"FontStretch", Role::Value(Kind::OneOf(FONT_STRETCHES))),
    (b"FontWeight", Role::Value(Kind::Number)),
    (b"Flags", Role::Value(Kind::Integer)),
    (b"FontBBox", Role::Value(Kind::Rect)),
    (b"ItalicAngle", Role::Value(Kind::Number)),
    (b"Ascent", Role::Value(Kind::Number)),
    (b"Descent", Role::Value(Kind::Number)),
    (b"Leading", Role::Value(Kind::Number)),
    (b"CapHeight", Role::Value(Kind::Number)),
    (b"XHeight", Role::Value(Kind::Number)),
    (b"StemV", Role::Value(Kind::Number)),
    (b"StemH", Role::Value(Kind::Number)),
    (b"AvgWidth", Role::Value(Kind::Number)),
    (b"MaxWidth", Role::Value(Kind::Number)),
    (b"MissingWidth", Role::Value(Kind::Number)),
    (b"CharSet", Role::Value(Kind::Text)),
    (b"FontFile", Role::FontProgram),
    (b"FontFile2", Role::FontProgram),
    (b"FontFile3", Role::FontProgram),
    (b"CIDSet", Role::Data),
];
const FONT_PROGRAM: Keys = &[
    (b"Length1", Role::Value(Kind::Integer)),
    (b"Length2", Role::Value(Kind::Integer)),
    (b"Length3", Role::Value(Kind::Integer)),
    (b"Subtype", Role::Value(Kind::OneOf(FONT_PROGRAM_SUBTYPES))),
];
const ENCODING: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"Encoding"]))),
    (b"BaseEncoding", Role::Value(Kind::OneOf(BASE_ENCODINGS))),
    (b"Differences", Role::Value(Kind::Differences)),
];
const CMAP_STREAM: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"CMap"]))),
    (b"CMapName", Role::Value(Kind::Name)),
    (b"CIDSystemInfo", Role::CidSystemInfo),
    (b"WMode", Role::Value(Kind::Integer)),
];
const CID_SYSTEM_INFO: Keys = &[
    (b"Registry", Role::Value(Kind::Printable)),
    (b"Ordering", Role::Value(Kind::Printable)),
    (b"Supplement", Role::Value(Kind::Integer)),
];
const IMAGE: Keys = &[
    (b"Width", Role::Value(Kind::Integer)),
    (b"Height", Role::Value(Kind::Integer)),
    (b"ColorSpace", Role::ColorSpace),
    (b"BitsPerComponent", Role::Value(Kind::Integer)),
    (b"Intent", Role::Value(Kind::OneOf(INTENTS))),
    (b"ImageMask", Role::Value(Kind::Boolean)),
    (b"Mask", Role::Mask),
    (b"SMask", Role::Image),
    (b"Decode", Role::Value(Kind::Numbers)),
    (b"Interpolate", Role::Value(Kind::Boolean)),
    (b"SMaskInData", Role::Value(Kind::Integer)),
    (b"Matte", Role::Value(Kind::Numbers)),
];
const FORM: Keys = &[
    (b"FormType", Role::Value(Kind::Integer)),
    (b"BBox", Role::Value(Kind::Rect)),
    (b"Matrix", Role::Value(Kind::Matrix)),
    (b"Resources", Role::Resources),
    (b"Group", Role::Group),
];
const GROUP: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"Group"]))),
    (b"S", Role::Value(Kind::OneOf(&[b"Transparency"]))),
    (b"CS", Role::ColorSpace),
    (b"I", Role::Value(Kind::Boolean)),
    (b"K", Role::Value(Kind::Boolean)),
];
const EXT_G_STATE: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"ExtGState"]))),
    (b"LW", Role::Value(Kind::Number)),
    (b"LC", Role::Value(Kind::Integer)),
    (b"LJ", Role::Value(Kind::Integer)),
    (b"ML", Role::Value(Kind::Number)),
    (b"D", Role::Value(Kind::Dash)),
    (b"RI", Role::Value(Kind::OneOf(INTENTS))),
    (b"OP", Role::Value(Kind::Boolean)),
    (b"op", Role::Value(Kind::Boolean)),
    (b"OPM", Role::Value(Kind::Integer)),
    (b"Font", Role::FontSetting),
    (b"BG", Role::NameOrFunction),
    (b"BG2", Role::NameOrFunction),
    (b"UCR", Role::NameOrFunction),
    (b"UCR2", Role::NameOrFunction),
    (b"TR", Role::NameOrFunction),
    (b"TR2", Role::NameOrFunction),
    (b"FL", Role::Value(Kind::Number)),
    (b"SM", Role::Value(Kind::Number)),
    (b"SA", Role::Value(Kind::Boolean)),
    (b"BM", Role::Value(Kind::BlendModes)),
    (b"SMask", Role::SoftMask),
    (b"CA", Role::Value(Kind::Number)),
    (b"ca", Role::Value(Kind::Number)),
    (b"AIS", Role::Value(Kind::Boolean)),
    (b"TK", Role::Value(Kind::Boolean)),
];
const SOFT_MASK: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"Mask"]))),
    (b"S", Role::Value(Kind::OneOf(&[b"Alpha", b"Luminosity"]))),
    (b"G", Role::Form),
    (b"BC", Role::Value(Kind::Numbers)),
    (b"TR", Role::NameOrFunction),
];
const ICC: Keys = &[
    (b"N", Role::Value(Kind::Integer)),
    (b"Alternate", Role::ColorSpace),
    (b"Range", Role::Value(Kind::Numbers)),
];
const CAL: Keys = &[
    (b"WhitePoint", Role::Value(Kind::Numbers)),
    (b"BlackPoint", Role::Value(Kind::Numbers)),
    (b"Gamma", Role::Value(Kind::NumberOrNumbers)),
    (b"Matrix", Role::Value(Kind::Matrix3)),
    (b"Range", Role::Value(Kind::Numbers)),
];
const DEVICE_N_ATTRIBUTES: Keys = &[
    (
        b"Subtype",
        Role::Value(Kind::OneOf(&[b"DeviceN", b"NChannel"])),
    ),
    (b"Colorants", Role::Map(Inner::ColorSpace)),
];
const TILING_PATTERN: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"Pattern"]))),
    (b"PatternType", Role::Value(Kind::Integer)),
    (b"PaintType", Role::Value(Kind::Integer)),
    (b"TilingType", Role::Value(Kind::Integer)),
    (b"BBox", Role::Value(Kind::Rect)),
    (b"XStep", Role::Value(Kind::Number)),
    (b"YStep", Role::Value(Kind::Number)),
    (b"Resources", Role::Resources),
    (b"Matrix", Role::Value(Kind::Matrix)),
];
const SHADING_PATTERN: Keys = &[
    (b"Type", Role::Value(Kind::OneOf(&[b"Pattern"]))),
    (b"PatternType", Role::Value(Kind::Integer)),
    (b"Shading", Role::Shading),
    (b"Matrix", Role::Value(Kind::Matrix)),
    (b"ExtGState", Role::ExtGState),
];
const SHADING: Keys = &[
    (b"ShadingType", Role::Value(Kind::Integer)),
    (b"ColorSpace", Role::ColorSpace),
    (b"Background", Role::Value(Kind::Numbers)),
    (b"BBox", Role::Value(Kind::Rect)),
    (b"AntiAlias", Role::Value(Kind::Boolean)),
    (b"Domain", Role::Value(Kind::Numbers)),
    (b"Coords", Role::Value(Kind::Numbers)),
    (b"Matrix", Role::Value(Kind::Matrix)),
    (b"Function", Role::Functions),
    (b"Extend", Role::Value(Kind::Booleans)),
    (b"BitsPerCoordinate", Role::Value(Kind::Integer)),
    (b"BitsPerComponent", Role::Value(Kind::Integer)),
    (b"BitsPerFlag", Role::Value(Kind::Integer)),
    (b"Decode", Role::Value(Kind::Numbers)),
    (b"VerticesPerRow", Role::Value(Kind::Integer)),
];
const FUNCTION: Keys = &[
    (b"FunctionType", Role::Value(Kind::Integer)),
    (b"Domain", Role::Value(Kind::Numbers)),
    (b"Range", Role::Value(Kind::Numbers)),
    (b"Size", Role::Value(Kind::Integers)),
    (b"BitsPerSample", Role::Value(Kind::Integer)),
    (b"Order", Role::Value(Kind::Integer)),
    (b"Encode", Role::Value(Kind::Numbers)),
    (b"Decode", Role::Value(Kind::Numbers)),
    (b"C0", Role::Value(Kind::Numbers)),
    (b"C1", Role::Value(Kind::Numbers)),
    (b"N", Role::Value(Kind::Number)),
    (b"Functions", Role::Functions),
    (b"Bounds", Role::Value(Kind::Numbers)),
];

/// Atributos de página herdados de nós intermediários da árvore.
#[derive(Clone, Copy, Default)]
struct Inherited<'a> {
    resources: Option<&'a Object>,
    media_box: Option<&'a Object>,
    crop_box: Option<&'a Object>,
    rotate: Option<&'a Object>,
}

/// Objeto da cópia, já com o papel resolvido.
enum Slot {
    Pending,
    Done(Object),
}

struct Copier<'a> {
    doc: &'a Document,
    cancel: &'a AtomicBool,
    steps: u64,
    max_steps: u64,
    expanded: usize,
    /// Bytes estimados da cópia (ver [`Copier::charge`]).
    bytes: usize,
    /// Fluxos na cópia.
    streams: usize,
    /// Objeto de origem e papel -> número na cópia.
    numbers: HashMap<(ObjectId, Role), u32>,
    slots: Vec<Slot>,
    queue: VecDeque<(ObjectId, Role, u32)>,
}

/// Recusa por estrutura que não pode ser copiada com segurança.
fn refuse() -> Rejection {
    Rejection::Uninspectable
}

fn canonical_filter(name: &[u8]) -> &[u8] {
    match name {
        b"Fl" => b"FlateDecode",
        b"AHx" => b"ASCIIHexDecode",
        b"A85" => b"ASCII85Decode",
        b"LZW" => b"LZWDecode",
        b"RL" => b"RunLengthDecode",
        b"CCF" => b"CCITTFaxDecode",
        b"DCT" => b"DCTDecode",
        other => other,
    }
}

fn general_filter(name: &[u8]) -> bool {
    matches!(
        name,
        b"FlateDecode"
            | b"ASCIIHexDecode"
            | b"ASCII85Decode"
            | b"LZWDecode"
            | b"RunLengthDecode"
            | b"BrotliDecode"
    )
}

fn image_filter_keys(name: &[u8]) -> Keys {
    match name {
        b"DCTDecode" => &[(b"ColorTransform", Role::Value(Kind::Integer))],
        b"CCITTFaxDecode" => &[
            (b"K", Role::Value(Kind::Integer)),
            (b"EndOfLine", Role::Value(Kind::Boolean)),
            (b"EncodedByteAlign", Role::Value(Kind::Boolean)),
            (b"Columns", Role::Value(Kind::Integer)),
            (b"Rows", Role::Value(Kind::Integer)),
            (b"EndOfBlock", Role::Value(Kind::Boolean)),
            (b"BlackIs1", Role::Value(Kind::Boolean)),
            (b"DamagedRowsBeforeError", Role::Value(Kind::Integer)),
        ],
        b"JBIG2Decode" => &[(b"JBIG2Globals", Role::Data)],
        b"FlateDecode" => &[
            (b"Predictor", Role::Value(Kind::Integer)),
            (b"Colors", Role::Value(Kind::Integer)),
            (b"BitsPerComponent", Role::Value(Kind::Integer)),
            (b"Columns", Role::Value(Kind::Integer)),
        ],
        _ => &[],
    }
}

impl<'a> Copier<'a> {
    fn step(&mut self) -> Result<(), Rejection> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(refuse());
        }
        if self.steps.is_multiple_of(CANCEL_EVERY) && self.cancel.load(Ordering::Relaxed) {
            return Err(refuse());
        }
        Ok(())
    }

    /// Resolve referências encadeadas; referência para objeto ausente vale `null`.
    fn resolve(&self, mut object: &'a Object) -> Result<(Option<ObjectId>, &'a Object), Rejection> {
        let mut id = None;
        for _ in 0..MAX_DEPTH {
            match object {
                Object::Reference(target) => {
                    id = Some(*target);
                    match self.doc.objects.get(target) {
                        Some(found) => object = found,
                        None => return Ok((id, &Object::Null)),
                    }
                }
                _ => return Ok((id, object)),
            }
        }
        Err(refuse())
    }

    fn dictionary(&self, object: &'a Object) -> Result<Option<&'a Dictionary>, Rejection> {
        Ok(match self.resolve(object)?.1 {
            Object::Dictionary(d) => Some(d),
            _ => None,
        })
    }

    /// Número na cópia para o objeto de origem no papel indicado.
    fn number_for(&mut self, id: ObjectId, role: Role) -> Result<u32, Rejection> {
        if let Some(number) = self.numbers.get(&(id, role)) {
            return Ok(*number);
        }
        self.reserve().inspect(|&number| {
            self.numbers.insert((id, role), number);
            self.queue.push_back((id, role, number));
        })
    }

    fn reserve(&mut self) -> Result<u32, Rejection> {
        if self.slots.len() >= MAX_OBJECTS {
            return Err(refuse());
        }
        self.slots.push(Slot::Pending);
        u32::try_from(self.slots.len()).map_err(|_| refuse())
    }

    /// Valor de uma chave permitida. Fluxos e dicionários com papel próprio continuam
    /// indiretos quando eram indiretos; valores simples são resolvidos em linha.
    fn child(
        &mut self,
        value: &'a Object,
        role: Role,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        self.step()?;
        if depth > MAX_DEPTH {
            return Err(refuse());
        }
        if let (Object::Reference(id), true) = (value, !matches!(role, Role::Value(_))) {
            let (_, target) = self.resolve(value)?;
            if !admissible(role, target) {
                return Ok(None);
            }
            return Ok(Some(Object::Reference((self.number_for(*id, role)?, 0))));
        }
        self.copy(value, role, depth)
    }

    /// Cópia de um valor direto (ou resolvido) no papel indicado. `None` quando o valor
    /// não serve para o papel: a chave fica fora da cópia.
    fn copy(
        &mut self,
        value: &'a Object,
        role: Role,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        self.step()?;
        if depth > MAX_DEPTH {
            return Err(refuse());
        }
        let (_, value) = self.resolve(value)?;
        Ok(match role {
            Role::Value(kind) => self.plain(value, kind, depth)?,
            Role::Resources => self.keyed(value, RESOURCES, depth)?,
            Role::Map(inner) => match value {
                Object::Dictionary(d) => {
                    let mut out = Dictionary::new();
                    for (key, item) in d.iter() {
                        self.charge(3 * key.len() + 2)?;
                        if !short(key) {
                            continue;
                        }
                        if let Some(item) = self.child(item, inner.role(), depth + 1)? {
                            out.set(key.clone(), item);
                        }
                    }
                    Some(Object::Dictionary(out))
                }
                _ => None,
            },
            Role::Content | Role::Data => match value {
                Object::Stream(s) => self.stream(s, &[], false, depth)?,
                _ => None,
            },
            Role::FontProgram => match value {
                Object::Stream(s) => self.stream(s, FONT_PROGRAM, false, depth)?,
                _ => None,
            },
            Role::Font => self.font(value, depth)?,
            Role::FontDescriptor => self.typed(value, b"FontDescriptor", FONT_DESCRIPTOR, depth)?,
            Role::Encoding => match value {
                Object::Name(n) if short(n) => Some(value.clone()),
                Object::Dictionary(_) => self.keyed(value, ENCODING, depth)?,
                // CMap incorporado (fonte composta) ou mapa de glifos em fluxo.
                Object::Stream(s) => self.stream(s, CMAP_STREAM, false, depth)?,
                _ => None,
            },
            Role::CidSystemInfo => self.keyed(value, CID_SYSTEM_INFO, depth)?,
            Role::XObject => match value {
                Object::Stream(s) => {
                    match s.dict.get(b"Subtype").ok().and_then(|n| n.as_name().ok()) {
                        Some(b"Image") => self.copy(value, Role::Image, depth)?,
                        Some(b"Form") => self.copy(value, Role::Form, depth)?,
                        _ => None,
                    }
                }
                _ => None,
            },
            Role::Image => match value {
                Object::Stream(s) => self.image(s, depth)?,
                _ => None,
            },
            Role::Form => match value {
                Object::Stream(s) => {
                    let mut copied = self.stream(s, FORM, false, depth)?;
                    if let Some(Object::Stream(out)) = copied.as_mut() {
                        prepend(&mut out.dict, b"Subtype", Object::Name(b"Form".to_vec()));
                        prepend(&mut out.dict, b"Type", Object::Name(b"XObject".to_vec()));
                    }
                    copied
                }
                _ => None,
            },
            Role::Group => self.keyed(value, GROUP, depth)?,
            Role::ExtGState => self.keyed(value, EXT_G_STATE, depth)?,
            Role::SoftMask => match value {
                Object::Name(n) if n.as_slice() == b"None" => Some(value.clone()),
                Object::Dictionary(_) => self.keyed(value, SOFT_MASK, depth)?,
                _ => None,
            },
            Role::ColorSpace => self.color_space(value, depth)?,
            Role::IccProfile => match value {
                Object::Stream(s) => self.stream(s, ICC, false, depth)?,
                _ => None,
            },
            Role::CalDictionary => self.keyed(value, CAL, depth)?,
            Role::DeviceNAttributes => self.keyed(value, DEVICE_N_ATTRIBUTES, depth)?,
            Role::Pattern => match value {
                Object::Stream(s) => self.stream(s, TILING_PATTERN, false, depth)?,
                Object::Dictionary(_) => self.keyed(value, SHADING_PATTERN, depth)?,
                _ => None,
            },
            Role::Shading => match value {
                Object::Stream(s) => self.stream(s, SHADING, false, depth)?,
                Object::Dictionary(_) => self.keyed(value, SHADING, depth)?,
                _ => None,
            },
            Role::Function => match value {
                Object::Stream(s) => self.stream(s, FUNCTION, false, depth)?,
                Object::Dictionary(_) => self.keyed(value, FUNCTION, depth)?,
                _ => None,
            },
            Role::NameOrFunction => match value {
                Object::Name(n) if FUNCTION_NAMES.contains(&n.as_slice()) => Some(value.clone()),
                Object::Name(_) => None,
                _ => self.copy(value, Role::Function, depth)?,
            },
            Role::Functions => match value {
                Object::Array(items) => self.list(items, Role::Function, depth)?,
                _ => self.copy(value, Role::Function, depth)?,
            },
            Role::FontList => match value {
                Object::Array(items) => self.list(items, Role::Font, depth)?,
                _ => None,
            },
            Role::FontSetting => match value {
                Object::Array(items) if items.len() == 2 => {
                    match (
                        self.child(&items[0], Role::Font, depth + 1)?,
                        self.plain(&items[1], Kind::Number, depth + 1)?,
                    ) {
                        (Some(font), Some(size)) => Some(Object::Array(vec![font, size])),
                        _ => None,
                    }
                }
                _ => None,
            },
            Role::Mask => match value {
                Object::Array(_) => self.plain(value, Kind::Integers, depth)?,
                Object::Stream(s) => self.image(s, depth)?,
                _ => None,
            },
        })
    }

    /// Lista em que todo item precisa servir para o papel.
    fn list(
        &mut self,
        items: &'a [Object],
        role: Role,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match self.child(item, role, depth + 1)? {
                Some(item) => out.push(item),
                None => return Ok(None),
            }
        }
        Ok(Some(Object::Array(out)))
    }

    /// Conta bytes da cópia e passos proporcionais a eles (revisão 010-fix3, B2): uma
    /// cadeia longa referida muitas vezes não é clonada sem limite, e a cópia inteira
    /// nunca passa do tamanho máximo entregue.
    fn charge(&mut self, bytes: usize) -> Result<(), Rejection> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes as u64 > MAX_SERVED_BYTES {
            return Err(refuse());
        }
        self.steps = self.steps.saturating_add(bytes as u64 / 256);
        self.step()
    }

    /// Valor simples do tipo pedido, resolvido em linha. Valor de outro tipo, dicionário
    /// ou fluxo não serve: a chave fica fora da cópia.
    fn plain(
        &mut self,
        value: &'a Object,
        kind: Kind,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        self.step()?;
        if depth > MAX_DEPTH {
            return Err(refuse());
        }
        let (_, value) = self.resolve(value)?;
        let number = |v: &Object| match v {
            Object::Integer(_) => true,
            Object::Real(r) => r.is_finite(),
            _ => false,
        };
        // Lista em que todo item tem o tipo do item; `size` fixa o tamanho.
        let list = |this: &mut Self, item: Kind, size: Option<usize>| {
            let Object::Array(items) = value else {
                return Ok(None);
            };
            if size.is_some_and(|n| n != items.len()) {
                return Ok(None);
            }
            this.charge(2)?;
            let mut out = Vec::with_capacity(items.len().min(4_096));
            for entry in items {
                match this.plain(entry, item, depth + 1)? {
                    Some(entry) => out.push(entry),
                    None => return Ok(None),
                }
            }
            Ok(Some(Object::Array(out)))
        };
        let scalar = match (kind, value) {
            (Kind::Number, v) if number(v) => true,
            (Kind::Integer, Object::Integer(_))
            | (Kind::Boolean, Object::Boolean(_))
            | (Kind::Name, Object::Name(_)) => true,
            (Kind::OneOf(set), Object::Name(n)) => set.contains(&n.as_slice()),
            (Kind::BlendModes, Object::Name(n)) => BLEND_MODES.contains(&n.as_slice()),
            (Kind::Text, Object::String(t, _)) => t.len() <= MAX_TEXT,
            (Kind::Printable, Object::String(t, _)) => {
                short(t) && t.iter().all(|b| (0x20..=0x7e).contains(b))
            }
            (Kind::NumberOrNumbers, v) if number(v) => true,
            _ => false,
        };
        if scalar {
            if let Object::Name(n) = value
                && !short(n)
            {
                return Ok(None);
            }
            let size = match value {
                Object::Name(n) => 3 * n.len() + 1,
                Object::String(t, _) => 2 * t.len() + 2,
                _ => 16,
            };
            self.charge(size)?;
            return Ok(Some(value.clone()));
        }
        match kind {
            Kind::Numbers | Kind::NumberOrNumbers => list(self, Kind::Number, None),
            Kind::Integers => list(self, Kind::Integer, None),
            Kind::Booleans => list(self, Kind::Boolean, None),
            Kind::Names => list(self, Kind::Name, None),
            Kind::BlendModes => list(self, Kind::OneOf(BLEND_MODES), None),
            Kind::Matrix => list(self, Kind::Number, Some(6)),
            Kind::Rect => list(self, Kind::Number, Some(4)),
            Kind::Matrix3 => list(self, Kind::Number, Some(9)),
            Kind::Differences | Kind::CidWidths | Kind::Dash => {
                let Object::Array(items) = value else {
                    return Ok(None);
                };
                if kind == Kind::Dash && items.len() != 2 {
                    return Ok(None);
                }
                self.charge(2)?;
                let mut out = Vec::with_capacity(items.len().min(4_096));
                for (index, entry) in items.iter().enumerate() {
                    let (_, resolved) = self.resolve(entry)?;
                    let item = match (kind, index, resolved) {
                        (Kind::Differences, _, Object::Integer(_)) => Kind::Integer,
                        (Kind::Differences, _, _) => Kind::Name,
                        (Kind::CidWidths, _, Object::Array(_)) => Kind::Numbers,
                        (Kind::CidWidths, _, _) => Kind::Number,
                        (_, 0, _) => Kind::Numbers,
                        _ => Kind::Number,
                    };
                    match self.plain(entry, item, depth + 1)? {
                        Some(entry) => out.push(entry),
                        None => return Ok(None),
                    }
                }
                Ok(Some(Object::Array(out)))
            }
            _ => Ok(None),
        }
    }

    /// Dicionário com as chaves permitidas, na ordem do original.
    fn keyed(
        &mut self,
        value: &'a Object,
        keys: Keys,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        let Object::Dictionary(d) = value else {
            return Ok(None);
        };
        Ok(Some(Object::Dictionary(self.filtered(d, keys, depth)?)))
    }

    /// Fonte: chaves de Type 3 só em fonte Type 3.
    fn font(&mut self, value: &'a Object, depth: usize) -> Result<Option<Object>, Rejection> {
        let Object::Dictionary(d) = value else {
            return Ok(None);
        };
        let type3 = match d.get(b"Subtype") {
            Ok(subtype) => self.resolve(subtype)?.1.as_name().ok() == Some(b"Type3"),
            Err(_) => false,
        };
        if !type3 {
            return self.typed(value, b"Font", FONT, depth);
        }
        let keys: Vec<_> = FONT.iter().chain(FONT_TYPE3).copied().collect();
        self.typed_with(value, b"Font", &keys, depth)
    }

    /// Dicionário de tipo fixo (`/Type` ausente ou igual ao esperado).
    fn typed(
        &mut self,
        value: &'a Object,
        kind: &[u8],
        keys: Keys,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        self.typed_with(value, kind, keys, depth)
    }

    fn typed_with(
        &mut self,
        value: &'a Object,
        kind: &[u8],
        keys: &[(&'static [u8], Role)],
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        let Object::Dictionary(d) = value else {
            return Ok(None);
        };
        if let Ok(found) = d.get(b"Type")
            && self.resolve(found)?.1.as_name().ok() != Some(kind)
        {
            return Ok(None);
        }
        let mut out = self.filtered(d, keys, depth)?;
        prepend(&mut out, b"Type", Object::Name(kind.to_vec()));
        Ok(Some(Object::Dictionary(out)))
    }

    fn filtered(
        &mut self,
        d: &'a Dictionary,
        keys: &[(&'static [u8], Role)],
        depth: usize,
    ) -> Result<Dictionary, Rejection> {
        let mut out = Dictionary::new();
        for (key, item) in d.iter() {
            self.step()?;
            let Some((_, role)) = keys.iter().find(|(k, _)| *k == key.as_slice()) else {
                continue;
            };
            self.charge(key.len() + 2)?;
            if let Some(item) = self.child(item, *role, depth + 1)? {
                out.set(key.clone(), item);
            }
        }
        Ok(out)
    }

    fn color_space(
        &mut self,
        value: &'a Object,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        let Object::Array(items) = value else {
            return Ok(match value {
                Object::Name(n) if COLOR_SPACE_NAMES.contains(&n.as_slice()) => Some(value.clone()),
                _ => None,
            });
        };
        let Some(family) = items
            .first()
            .map(|f| self.resolve(f))
            .transpose()?
            .and_then(|(_, f)| f.as_name().ok())
        else {
            return Ok(None);
        };
        let family_name = Object::Name(family.to_vec());
        let rest = &items[1..];
        let mut out = vec![family_name];
        let roles: &[Role] = match family {
            b"ICCBased" => &[Role::IccProfile],
            b"CalGray" | b"CalRGB" | b"Lab" => &[Role::CalDictionary],
            b"Indexed" | b"I" => &[Role::ColorSpace, Role::Value(Kind::Integer), Role::Data],
            b"Separation" => &[Role::Value(Kind::Name), Role::ColorSpace, Role::Function],
            b"DeviceN" => &[
                Role::Value(Kind::Names),
                Role::ColorSpace,
                Role::Function,
                Role::DeviceNAttributes,
            ],
            b"Pattern" => &[Role::ColorSpace],
            b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"G" | b"RGB" | b"CMYK" => &[],
            _ => return Ok(None),
        };
        if rest.len() > roles.len() {
            return Ok(None);
        }
        for (index, item) in rest.iter().enumerate() {
            let mut role = roles[index];
            // Tabela de cores indexadas: cadeia direta ou fluxo.
            if role == Role::Data && matches!(self.resolve(item)?.1, Object::String(..)) {
                role = Role::Value(Kind::Text);
            }
            match self.child(item, role, depth + 1)? {
                Some(item) => out.push(item),
                None => return Ok(None),
            }
        }
        Ok(Some(Object::Array(out)))
    }

    fn image(&mut self, s: &'a Stream, depth: usize) -> Result<Option<Object>, Rejection> {
        let mut copied = self.stream(s, IMAGE, true, depth)?;
        if let Some(Object::Stream(out)) = copied.as_mut() {
            prepend(&mut out.dict, b"Subtype", Object::Name(b"Image".to_vec()));
            prepend(&mut out.dict, b"Type", Object::Name(b"XObject".to_vec()));
        }
        Ok(copied)
    }

    /// Lista de filtros e parâmetros, resolvidos.
    fn filters(&mut self, d: &'a Dictionary, depth: usize) -> Result<Chain<'a>, Rejection> {
        let mut names = Vec::new();
        if let Ok(filter) = d.get(b"Filter") {
            match self.resolve(filter)?.1 {
                Object::Null => {}
                Object::Name(n) => names.push(canonical_filter(n).to_vec()),
                Object::Array(items) => {
                    for item in items {
                        match self.resolve(item)?.1 {
                            Object::Name(n) => names.push(canonical_filter(n).to_vec()),
                            _ => return Err(refuse()),
                        }
                    }
                }
                _ => return Err(refuse()),
            }
        }
        if names.len() > 4 || depth > MAX_DEPTH {
            return Err(refuse());
        }
        let mut parms = vec![None; names.len()];
        if let Ok(value) = d.get(b"DecodeParms") {
            match self.resolve(value)?.1 {
                Object::Null => {}
                Object::Dictionary(p) if names.len() == 1 => parms[0] = Some(p),
                Object::Array(items) => {
                    for (slot, item) in parms.iter_mut().zip(items) {
                        *slot = self.dictionary(item)?;
                    }
                }
                _ => return Err(refuse()),
            }
        }
        Ok((names, parms))
    }

    /// Fluxo com as chaves permitidas e dados gravados de novo (ver o início do módulo).
    fn stream(
        &mut self,
        s: &'a Stream,
        keys: Keys,
        image: bool,
        depth: usize,
    ) -> Result<Option<Object>, Rejection> {
        if [&b"F"[..], b"FFilter", b"FDecodeParms"]
            .iter()
            .any(|k| s.dict.has(k))
        {
            return Err(refuse());
        }
        let (names, parms) = self.filters(&s.dict, depth)?;
        let mut dict = self.filtered(&s.dict, keys, depth)?;
        // Imagem já protegida em hexadecimal por uma cópia anterior: o hexadecimal é
        // decodificado e o filtro de imagem segue a regra de imagem.
        let (names, parms, content) = match names.as_slice() {
            [hex, only] if image && hex == b"ASCIIHexDecode" && !general_filter(only) => {
                let mut direct = Dictionary::new();
                direct.set("Filter", Object::Name(hex.clone()));
                let decoded = Stream::new(direct, s.content.clone())
                    .decompressed_content_with_limit(s.content.len())
                    .map_err(|_| refuse())?;
                (
                    vec![only.clone()],
                    vec![parms[1]],
                    std::borrow::Cow::Owned(decoded),
                )
            }
            _ => (names, parms, std::borrow::Cow::Borrowed(&s.content)),
        };
        let raw = image
            && match names.as_slice() {
                [] => true,
                [only] => only == b"FlateDecode" || !general_filter(only),
                _ => false,
            };
        // Filtros e parâmetros da cópia, na ordem de decodificação.
        let mut out_filters: Vec<Object> = Vec::new();
        let mut out_parms: Vec<Object> = Vec::new();
        let data = if raw {
            if let [only] = names.as_slice() {
                if !matches!(
                    only.as_slice(),
                    b"FlateDecode"
                        | b"DCTDecode"
                        | b"JPXDecode"
                        | b"CCITTFaxDecode"
                        | b"JBIG2Decode"
                ) {
                    return Err(refuse());
                }
                out_filters.push(Object::Name(only.clone()));
                let mut copied_parms = Object::Null;
                if let Some(p) = parms[0] {
                    let p = self.filtered(p, image_filter_keys(only), depth + 1)?;
                    if !p.is_empty() {
                        copied_parms = Object::Dictionary(p);
                    }
                }
                out_parms.push(copied_parms);
            }
            content.into_owned()
        } else {
            if !names.iter().all(|n| general_filter(n)) {
                return Err(refuse());
            }
            // Fluxo com filtros e parâmetros diretos para o decodificador do leitor.
            let mut direct = Dictionary::new();
            if !names.is_empty() {
                direct.set(
                    "Filter",
                    Object::Array(names.iter().cloned().map(Object::Name).collect()),
                );
                direct.set(
                    "DecodeParms",
                    Object::Array(
                        parms
                            .iter()
                            .map(|p| p.map_or(Object::Null, |p| Object::Dictionary(p.clone())))
                            .collect(),
                    ),
                );
            }
            let decoder = Stream::new(direct, content.into_owned());
            let remaining = MAX_EXPANDED_BYTES.saturating_sub(self.expanded);
            let plain = decoder
                .decompressed_content_with_limit(remaining)
                .map_err(|_| refuse())?;
            self.expanded = self.expanded.saturating_add(plain.len());
            if self.expanded > MAX_EXPANDED_BYTES {
                return Err(refuse());
            }
            self.steps = self.steps.saturating_add(plain.len() as u64 / 4_096);
            self.step()?;
            out_filters.push(Object::Name(b"FlateDecode".to_vec()));
            out_parms.push(Object::Null);
            miniz_oxide::deflate::compress_to_vec_zlib(&plain, 6)
        };
        // Dados que formariam palavra de estrutura ou nome ativo nos bytes do arquivo
        // (bloco não compactado, imagem com bytes coincidentes) vão em hexadecimal.
        self.steps = self.steps.saturating_add(data.len() as u64 / 1_024);
        self.step()?;
        let data = if pdf::exposes_structure(&data) {
            out_filters.insert(0, Object::Name(b"ASCIIHexDecode".to_vec()));
            out_parms.insert(0, Object::Null);
            hex(&data)
        } else {
            data
        };
        match out_filters.len() {
            0 => {}
            1 => {
                dict.set("Filter", out_filters.remove(0));
                if let Object::Dictionary(p) = out_parms.remove(0) {
                    dict.set("DecodeParms", Object::Dictionary(p));
                }
            }
            _ => {
                dict.set("Filter", Object::Array(out_filters));
                if out_parms.iter().any(|p| !matches!(p, Object::Null)) {
                    dict.set("DecodeParms", Object::Array(out_parms));
                }
            }
        }
        self.charge(data.len() + 64)?;
        // Mesmo limite de fluxos da verificação da cópia: a recusa vem aqui, sem gastar a
        // verificação.
        self.streams += 1;
        if self.streams > MAX_PDF_STREAMS {
            return Err(refuse());
        }
        Ok(Some(Object::Stream(Stream::new(dict, data))))
    }

    /// Página com atributos herdados resolvidos.
    fn page(
        &mut self,
        d: &'a Dictionary,
        inherited: Inherited<'a>,
        parent: u32,
    ) -> Result<Object, Rejection> {
        let mut out = Dictionary::new();
        out.set("Type", Object::Name(b"Page".to_vec()));
        out.set("Parent", Object::Reference((parent, 0)));
        let attribute = |key: &[u8], fallback: Option<&'a Object>| d.get(key).ok().or(fallback);
        let media = match attribute(b"MediaBox", inherited.media_box)
            .map(|m| self.rectangle(m))
            .transpose()?
        {
            Some(Some(rect)) => rect,
            // Sem tamanho válido: carta, como os leitores assumem.
            _ => Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
        };
        out.set("MediaBox", media);
        if let Some(crop) = attribute(b"CropBox", inherited.crop_box)
            && let Some(rect) = self.rectangle(crop)?
        {
            out.set("CropBox", rect);
        }
        if let Some(rotate) = attribute(b"Rotate", inherited.rotate)
            && let Object::Integer(angle) = self.resolve(rotate)?.1
            && angle % 90 == 0
        {
            out.set("Rotate", Object::Integer(angle.rem_euclid(360)));
        }
        if let Some(resources) = attribute(b"Resources", inherited.resources)
            && let Some(copied) = self.child(resources, Role::Resources, 1)?
        {
            out.set("Resources", copied);
        }
        if let Ok(contents) = d.get(b"Contents") {
            let copied = match self.resolve(contents)?.1 {
                Object::Array(items) => {
                    let mut list = Vec::new();
                    for item in items {
                        if let Some(item) = self.child(item, Role::Content, 1)? {
                            list.push(item);
                        }
                    }
                    Some(Object::Array(list))
                }
                Object::Stream(_) => self.child(contents, Role::Content, 1)?,
                _ => None,
            };
            if let Some(copied) = copied {
                out.set("Contents", copied);
            }
        }
        if let Ok(group) = d.get(b"Group")
            && let Some(copied) = self.child(group, Role::Group, 1)?
        {
            out.set("Group", copied);
        }
        Ok(Object::Dictionary(out))
    }

    /// Retângulo de quatro números finitos.
    fn rectangle(&mut self, value: &'a Object) -> Result<Option<Object>, Rejection> {
        let Object::Array(items) = self.resolve(value)?.1 else {
            return Ok(None);
        };
        if items.len() != 4 {
            return Ok(None);
        }
        let mut out = Vec::with_capacity(4);
        for item in items {
            match self.resolve(item)?.1 {
                item @ Object::Integer(_) => out.push(item.clone()),
                item @ Object::Real(r) if r.is_finite() => out.push(item.clone()),
                _ => return Ok(None),
            }
        }
        Ok(Some(Object::Array(out)))
    }

    /// Páginas na ordem da árvore, com atributos herdados. Ciclo, profundidade ou
    /// quantidade excessiva recusam o arquivo.
    fn pages(
        &mut self,
        root: &'a Dictionary,
    ) -> Result<Vec<(&'a Dictionary, Inherited<'a>)>, Rejection> {
        let pages = root.get(b"Pages").map_err(|_| refuse())?;
        let mut seen: HashSet<ObjectId> = HashSet::new();
        let mut found = Vec::new();
        // Pilha de (nó, herança, profundidade), visitada em ordem.
        let mut stack: Vec<(&'a Object, Inherited<'a>, usize)> =
            vec![(pages, Inherited::default(), 0)];
        while let Some((node, inherited, depth)) = stack.pop() {
            self.step()?;
            if depth > MAX_DEPTH {
                return Err(refuse());
            }
            let (id, node) = self.resolve(node)?;
            if let Some(id) = id
                && !seen.insert(id)
            {
                return Err(refuse());
            }
            let Object::Dictionary(d) = node else {
                continue;
            };
            let mut here = inherited;
            for (key, slot) in [
                (&b"Resources"[..], &mut here.resources),
                (b"MediaBox", &mut here.media_box),
                (b"CropBox", &mut here.crop_box),
                (b"Rotate", &mut here.rotate),
            ] {
                if let Ok(value) = d.get(key) {
                    *slot = Some(value);
                }
            }
            let kind = d.get(b"Type").ok().and_then(|t| t.as_name().ok());
            match (kind, d.get(b"Kids")) {
                (Some(b"Pages"), Ok(kids)) | (None, Ok(kids)) => {
                    let Object::Array(kids) = self.resolve(kids)?.1 else {
                        continue;
                    };
                    for kid in kids.iter().rev() {
                        stack.push((kid, here, depth + 1));
                    }
                }
                (Some(b"Page"), _) | (None, Err(_)) => {
                    found.push((d, inherited));
                    if found.len() > MAX_PAGES {
                        return Err(refuse());
                    }
                }
                _ => {}
            }
        }
        if found.is_empty() {
            return Err(refuse());
        }
        Ok(found)
    }

    fn run(mut self) -> Result<Vec<u8>, Rejection> {
        let root = self.doc.trailer.get(b"Root").map_err(|_| refuse())?;
        let root = self.dictionary(root)?.ok_or_else(refuse)?;
        let catalog = self.reserve()?;
        let tree = self.reserve()?;
        let pages = self.pages(root)?;
        let mut kids = Vec::with_capacity(pages.len());
        let mut numbers = Vec::with_capacity(pages.len());
        for _ in &pages {
            let number = self.reserve()?;
            numbers.push(number);
            kids.push(Object::Reference((number, 0)));
        }
        for ((dictionary, inherited), number) in pages.iter().zip(&numbers) {
            // Atributos herdados são de nós ancestrais: as chaves da própria página
            // valem primeiro.
            let page = self.page(dictionary, *inherited, tree)?;
            self.slots[*number as usize - 1] = Slot::Done(page);
        }
        let count = kids.len() as i64;
        let mut tree_dict = Dictionary::new();
        tree_dict.set("Type", Object::Name(b"Pages".to_vec()));
        tree_dict.set("Kids", Object::Array(kids));
        tree_dict.set("Count", Object::Integer(count));
        self.slots[tree as usize - 1] = Slot::Done(Object::Dictionary(tree_dict));
        let mut catalog_dict = Dictionary::new();
        catalog_dict.set("Type", Object::Name(b"Catalog".to_vec()));
        catalog_dict.set("Pages", Object::Reference((tree, 0)));
        self.slots[catalog as usize - 1] = Slot::Done(Object::Dictionary(catalog_dict));
        while let Some((id, role, number)) = self.queue.pop_front() {
            self.step()?;
            let source = self.doc.objects.get(&id).unwrap_or(&Object::Null);
            let copied = self.copy(source, role, 1)?.unwrap_or(Object::Null);
            self.slots[number as usize - 1] = Slot::Done(copied);
        }
        let objects = self
            .slots
            .into_iter()
            .map(|slot| match slot {
                Slot::Done(object) => Ok(object),
                Slot::Pending => Err(refuse()),
            })
            .collect::<Result<Vec<_>, _>>()?;
        write(&objects, catalog)
    }
}

/// Tipo de objeto que pode ter o papel: confere antes de reservar número na cópia, para
/// que a cópia não tenha objetos vazios no lugar de valores descartados.
fn admissible(role: Role, target: &Object) -> bool {
    fn subtype(s: &Stream) -> Option<&[u8]> {
        s.dict.get(b"Subtype").ok().and_then(|n| n.as_name().ok())
    }
    match (role, target) {
        (_, Object::Null) => false,
        (Role::XObject, Object::Stream(s)) => matches!(subtype(s), Some(b"Image" | b"Form")),
        (Role::XObject, _) => false,
        (
            Role::Content
            | Role::Data
            | Role::FontProgram
            | Role::Image
            | Role::Form
            | Role::IccProfile,
            other,
        ) => matches!(other, Object::Stream(_)),
        (
            Role::Resources
            | Role::Map(_)
            | Role::Font
            | Role::FontDescriptor
            | Role::CidSystemInfo
            | Role::Group
            | Role::ExtGState
            | Role::CalDictionary
            | Role::DeviceNAttributes,
            other,
        ) => matches!(other, Object::Dictionary(_)),
        _ => true,
    }
}

/// Chave colocada no início do dicionário (tipo e subtipo primeiro, como na norma).
fn prepend(d: &mut Dictionary, key: &[u8], value: Object) {
    let mut out = Dictionary::new();
    out.set(key.to_vec(), value);
    for (k, v) in d.iter() {
        if k.as_slice() != key {
            out.set(k.clone(), v.clone());
        }
    }
    *d = out;
}

/// Regrava o PDF de forma canônica. Protegido por senha: [`Rejection::Encrypted`];
/// leitura impossível, sem páginas ou fora dos limites: [`Rejection::Uninspectable`].
/// `cancel` interrompe a cópia (não a leitura inicial) no próximo ponto de consulta.
pub fn rewrite(original: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>, Rejection> {
    rewrite_with(original, cancel, MAX_STEPS).map(|(copy, _)| copy)
}

/// O que o original tinha e a cópia não tem, para avisar a pessoa sobre este arquivo
/// (revisão 010-fix3, I4).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Removed {
    /// Marcações: comentários, nuvens, carimbos, destaques, desenhos e notas (anotações
    /// que não são ligação, campo de formulário nem janela de comentário).
    pub markups: u32,
    /// Assinaturas digitais embutidas (dicionários `/Type /Sig`).
    pub signatures: u32,
}

/// [`rewrite`] e o que o original tinha e a cópia descartou.
pub fn rewrite_counting(
    original: &[u8],
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Removed), Rejection> {
    rewrite_with(original, cancel, MAX_STEPS)
}

fn removed(doc: &Document, cancel: &AtomicBool) -> Result<Removed, Rejection> {
    let mut found = Removed::default();
    for (index, object) in doc.objects.values().enumerate() {
        if index % 4_096 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(refuse());
        }
        let dictionary = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            _ => continue,
        };
        let name = |key: &[u8]| dictionary.get(key).ok().and_then(|n| n.as_name().ok());
        match (name(b"Type"), name(b"Subtype")) {
            (Some(b"Sig"), _) => found.signatures = found.signatures.saturating_add(1),
            (Some(b"Annot") | None, Some(subtype))
                if !matches!(subtype, b"Link" | b"Widget" | b"Popup")
                    && dictionary.has(b"Rect")
                    && matches!(
                        subtype,
                        b"Text"
                            | b"FreeText"
                            | b"Line"
                            | b"Square"
                            | b"Circle"
                            | b"Polygon"
                            | b"PolyLine"
                            | b"Highlight"
                            | b"Underline"
                            | b"Squiggly"
                            | b"StrikeOut"
                            | b"Stamp"
                            | b"Caret"
                            | b"Ink"
                            | b"FileAttachment"
                            | b"Redact"
                    ) =>
            {
                found.markups = found.markups.saturating_add(1);
            }
            _ => {}
        }
    }
    Ok(found)
}

/// [`rewrite`] com orçamento de passos informado (testes usam orçamentos menores).
fn rewrite_with(
    original: &[u8],
    cancel: &AtomicBool,
    max_steps: u64,
) -> Result<(Vec<u8>, Removed), Rejection> {
    let encrypted_marker = original.windows(8).any(|w| w == b"/Encrypt");
    let options = LoadOptions {
        password: None,
        filter: None,
        strict: false,
        max_decompressed_size: Some(MAX_EXPANDED_BYTES),
        force_reconstruct: false,
    };
    let loaded = std::panic::catch_unwind(|| Document::load_mem_with_options(original, options));
    let doc = match loaded {
        Ok(Ok(doc)) => doc,
        _ if encrypted_marker => return Err(Rejection::Encrypted),
        _ => return Err(refuse()),
    };
    if doc.was_encrypted() || doc.trailer.has(b"Encrypt") || encrypted_marker {
        return Err(Rejection::Encrypted);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(refuse());
    }
    let copy = copy_document(&doc, cancel, max_steps)?;
    Ok((copy, removed(&doc, cancel)?))
}

/// Regravação de um documento já lido.
fn copy_document(
    doc: &Document,
    cancel: &AtomicBool,
    max_steps: u64,
) -> Result<Vec<u8>, Rejection> {
    let copier = Copier {
        doc,
        cancel,
        steps: 0,
        max_steps,
        expanded: 0,
        bytes: 0,
        streams: 0,
        numbers: HashMap::new(),
        slots: Vec::new(),
        queue: VecDeque::new(),
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| copier.run()))
        .unwrap_or_else(|_| Err(refuse()))
}

/// Confere que `copy` é uma cópia canônica que segue a lista de permissão e a tipagem
/// (revisão 010-fix4, I4): lida pela leitura estrita de [`crate::canonical`] (sem o
/// leitor completo) e regravada, tem de dar exatamente os mesmos bytes. Qualquer chave
/// fora da lista, valor de outro tipo, nome fora do conjunto, objeto que não é alcançado
/// a partir do catálogo ou forma diferente da escrita canônica muda os bytes e recusa.
/// No servidor, roda só no segundo processo filho, sobre a cópia recebida do primeiro.
pub fn conforms(copy: &[u8], cancel: &AtomicBool) -> Result<(), Rejection> {
    let doc = crate::canonical::read(copy)?;
    let again = copy_document(&doc, cancel, MAX_STEPS)?;
    if again == copy { Ok(()) } else { Err(refuse()) }
}

// ---------------------------------------------------------------------------
// Escrita canônica.

fn write(objects: &[Object], root: u32) -> Result<Vec<u8>, Rejection> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        match object {
            Object::Stream(s) => {
                let mut dict = s.dict.clone();
                dict.remove(b"Length");
                let mut header = Dictionary::new();
                header.set("Length", Object::Integer(s.content.len() as i64));
                for (k, v) in dict.iter() {
                    header.set(k.clone(), v.clone());
                }
                value(&mut out, &Object::Dictionary(header), 0)?;
                room(&out, s.content.len())?;
                out.extend_from_slice(b"\nstream\n");
                out.extend_from_slice(&s.content);
                out.extend_from_slice(b"\nendstream");
            }
            other => value(&mut out, other, 0)?,
        }
        out.extend_from_slice(b"\nendobj\n");
        room(&out, 0)?;
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f\r\n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root {root} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

/// Dados em hexadecimal maiúsculo, terminados por `>` (filtro `ASCIIHexDecode`).
fn hex(data: &[u8]) -> Vec<u8> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = Vec::with_capacity(2 * data.len() + 1);
    for &b in data {
        out.push(HEX[usize::from(b >> 4)]);
        out.push(HEX[usize::from(b & 0x0f)]);
    }
    out.push(b'>');
    out
}

/// A escrita para assim que a cópia passaria do tamanho máximo entregue (revisão
/// 010-fix3, B2): a saída nunca é montada inteira para só depois ser recusada.
fn room(out: &[u8], extra: usize) -> Result<(), Rejection> {
    if (out.len() as u64).saturating_add(extra as u64) > MAX_SERVED_BYTES {
        return Err(refuse());
    }
    Ok(())
}

fn regular(b: u8) -> bool {
    (0x21..=0x7e).contains(&b)
        && !matches!(
            b,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%' | b'#'
        )
}

/// Número real sem expoente, com até oito casas e sem zeros à direita.
fn real(out: &mut Vec<u8>, r: f64) -> Result<(), Rejection> {
    if !r.is_finite() || r.abs() >= 1e12 {
        return Err(refuse());
    }
    let mut text = format!("{r:.8}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" || text.is_empty() {
        text = "0".to_owned();
    }
    out.extend_from_slice(text.as_bytes());
    Ok(())
}

fn value(out: &mut Vec<u8>, object: &Object, depth: usize) -> Result<(), Rejection> {
    if depth > MAX_DEPTH + 4 {
        return Err(refuse());
    }
    match object {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Boolean(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Object::Integer(i) => out.extend_from_slice(i.to_string().as_bytes()),
        Object::Real(r) => real(out, *r)?,
        Object::Name(name) => {
            out.push(b'/');
            for &b in name {
                if regular(b) {
                    out.push(b);
                } else {
                    out.extend_from_slice(format!("#{b:02X}").as_bytes());
                }
            }
        }
        Object::String(bytes, _) => {
            room(out, 2 * bytes.len() + 2)?;
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push(b'<');
            for &b in bytes {
                out.push(HEX[usize::from(b >> 4)]);
                out.push(HEX[usize::from(b & 0x0f)]);
            }
            out.push(b'>');
        }
        Object::Array(items) => {
            room(out, items.len())?;
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b' ');
                }
                value(out, item, depth + 1)?;
            }
            out.push(b']');
        }
        Object::Dictionary(d) => {
            out.extend_from_slice(b"<<");
            for (key, item) in d.iter() {
                out.push(b' ');
                value(out, &Object::Name(key.clone()), depth + 1)?;
                out.push(b' ');
                value(out, item, depth + 1)?;
            }
            out.extend_from_slice(b" >>");
        }
        Object::Reference((number, _)) => out.extend_from_slice(format!("{number} 0 R").as_bytes()),
        // Fluxos são sempre objetos indiretos na cópia.
        Object::Stream(_) => return Err(refuse()),
    }
    Ok(())
}

#[cfg(test)]
#[path = "copy_tests.rs"]
mod tests;
