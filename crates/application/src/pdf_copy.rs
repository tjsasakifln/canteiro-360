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
//!   usa para desenhar.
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
//! Limites: orçamento de passos, cancelamento cooperativo, limite de páginas, de objetos
//! copiados, de aninhamento e de expansão. A leitura do arquivo pelo [`lopdf`] não é
//! interrompível; o chamador limita quantas leituras correm ao mesmo tempo e o prazo de
//! espera pela resposta.
use canteiro_domain::documents::{MAX_EXPANDED_BYTES, Rejection};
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

/// Papel de um valor na exibição da página: decide quais chaves são copiadas.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Role {
    /// Número, booleano, nome, cadeia ou lista deles; referências são resolvidas em linha.
    Plain,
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
    (b"ProcSet", Role::Plain),
];
const FONT: Keys = &[
    (b"Type", Role::Plain),
    (b"Subtype", Role::Plain),
    (b"BaseFont", Role::Plain),
    (b"FirstChar", Role::Plain),
    (b"LastChar", Role::Plain),
    (b"Widths", Role::Plain),
    (b"FontDescriptor", Role::FontDescriptor),
    (b"Encoding", Role::Encoding),
    (b"ToUnicode", Role::Data),
    (b"DescendantFonts", Role::FontList),
    (b"CIDSystemInfo", Role::CidSystemInfo),
    (b"DW", Role::Plain),
    (b"W", Role::Plain),
    (b"DW2", Role::Plain),
    (b"W2", Role::Plain),
    (b"CIDToGIDMap", Role::Encoding),
    // Fonte Type 3: glifos desenhados por fluxos de conteúdo.
    (b"FontBBox", Role::Plain),
    (b"FontMatrix", Role::Plain),
    (b"CharProcs", Role::Map(Inner::Content)),
    (b"Resources", Role::Resources),
];
const FONT_DESCRIPTOR: Keys = &[
    (b"Type", Role::Plain),
    (b"FontName", Role::Plain),
    (b"FontFamily", Role::Plain),
    (b"FontStretch", Role::Plain),
    (b"FontWeight", Role::Plain),
    (b"Flags", Role::Plain),
    (b"FontBBox", Role::Plain),
    (b"ItalicAngle", Role::Plain),
    (b"Ascent", Role::Plain),
    (b"Descent", Role::Plain),
    (b"Leading", Role::Plain),
    (b"CapHeight", Role::Plain),
    (b"XHeight", Role::Plain),
    (b"StemV", Role::Plain),
    (b"StemH", Role::Plain),
    (b"AvgWidth", Role::Plain),
    (b"MaxWidth", Role::Plain),
    (b"MissingWidth", Role::Plain),
    (b"CharSet", Role::Plain),
    (b"FontFile", Role::FontProgram),
    (b"FontFile2", Role::FontProgram),
    (b"FontFile3", Role::FontProgram),
    (b"CIDSet", Role::Data),
];
const FONT_PROGRAM: Keys = &[
    (b"Length1", Role::Plain),
    (b"Length2", Role::Plain),
    (b"Length3", Role::Plain),
    (b"Subtype", Role::Plain),
];
const ENCODING: Keys = &[
    (b"Type", Role::Plain),
    (b"BaseEncoding", Role::Plain),
    (b"Differences", Role::Plain),
];
const CMAP_STREAM: Keys = &[
    (b"Type", Role::Plain),
    (b"CMapName", Role::Plain),
    (b"CIDSystemInfo", Role::CidSystemInfo),
    (b"WMode", Role::Plain),
];
const CID_SYSTEM_INFO: Keys = &[
    (b"Registry", Role::Plain),
    (b"Ordering", Role::Plain),
    (b"Supplement", Role::Plain),
];
const IMAGE: Keys = &[
    (b"Width", Role::Plain),
    (b"Height", Role::Plain),
    (b"ColorSpace", Role::ColorSpace),
    (b"BitsPerComponent", Role::Plain),
    (b"Intent", Role::Plain),
    (b"ImageMask", Role::Plain),
    (b"Mask", Role::Mask),
    (b"SMask", Role::Image),
    (b"Decode", Role::Plain),
    (b"Interpolate", Role::Plain),
    (b"SMaskInData", Role::Plain),
    (b"Matte", Role::Plain),
];
const FORM: Keys = &[
    (b"FormType", Role::Plain),
    (b"BBox", Role::Plain),
    (b"Matrix", Role::Plain),
    (b"Resources", Role::Resources),
    (b"Group", Role::Group),
];
const GROUP: Keys = &[
    (b"Type", Role::Plain),
    (b"S", Role::Plain),
    (b"CS", Role::ColorSpace),
    (b"I", Role::Plain),
    (b"K", Role::Plain),
];
const EXT_G_STATE: Keys = &[
    (b"Type", Role::Plain),
    (b"LW", Role::Plain),
    (b"LC", Role::Plain),
    (b"LJ", Role::Plain),
    (b"ML", Role::Plain),
    (b"D", Role::Plain),
    (b"RI", Role::Plain),
    (b"OP", Role::Plain),
    (b"op", Role::Plain),
    (b"OPM", Role::Plain),
    (b"Font", Role::FontSetting),
    (b"BG", Role::NameOrFunction),
    (b"BG2", Role::NameOrFunction),
    (b"UCR", Role::NameOrFunction),
    (b"UCR2", Role::NameOrFunction),
    (b"TR", Role::NameOrFunction),
    (b"TR2", Role::NameOrFunction),
    (b"FL", Role::Plain),
    (b"SM", Role::Plain),
    (b"SA", Role::Plain),
    (b"BM", Role::Plain),
    (b"SMask", Role::SoftMask),
    (b"CA", Role::Plain),
    (b"ca", Role::Plain),
    (b"AIS", Role::Plain),
    (b"TK", Role::Plain),
];
const SOFT_MASK: Keys = &[
    (b"Type", Role::Plain),
    (b"S", Role::Plain),
    (b"G", Role::Form),
    (b"BC", Role::Plain),
    (b"TR", Role::NameOrFunction),
];
const ICC: Keys = &[
    (b"N", Role::Plain),
    (b"Alternate", Role::ColorSpace),
    (b"Range", Role::Plain),
];
const CAL: Keys = &[
    (b"WhitePoint", Role::Plain),
    (b"BlackPoint", Role::Plain),
    (b"Gamma", Role::Plain),
    (b"Matrix", Role::Plain),
    (b"Range", Role::Plain),
];
const DEVICE_N_ATTRIBUTES: Keys = &[
    (b"Subtype", Role::Plain),
    (b"Colorants", Role::Map(Inner::ColorSpace)),
];
const TILING_PATTERN: Keys = &[
    (b"Type", Role::Plain),
    (b"PatternType", Role::Plain),
    (b"PaintType", Role::Plain),
    (b"TilingType", Role::Plain),
    (b"BBox", Role::Plain),
    (b"XStep", Role::Plain),
    (b"YStep", Role::Plain),
    (b"Resources", Role::Resources),
    (b"Matrix", Role::Plain),
];
const SHADING_PATTERN: Keys = &[
    (b"Type", Role::Plain),
    (b"PatternType", Role::Plain),
    (b"Shading", Role::Shading),
    (b"Matrix", Role::Plain),
    (b"ExtGState", Role::ExtGState),
];
const SHADING: Keys = &[
    (b"ShadingType", Role::Plain),
    (b"ColorSpace", Role::ColorSpace),
    (b"Background", Role::Plain),
    (b"BBox", Role::Plain),
    (b"AntiAlias", Role::Plain),
    (b"Domain", Role::Plain),
    (b"Coords", Role::Plain),
    (b"Matrix", Role::Plain),
    (b"Function", Role::Functions),
    (b"Extend", Role::Plain),
    (b"BitsPerCoordinate", Role::Plain),
    (b"BitsPerComponent", Role::Plain),
    (b"BitsPerFlag", Role::Plain),
    (b"Decode", Role::Plain),
    (b"VerticesPerRow", Role::Plain),
];
const FUNCTION: Keys = &[
    (b"FunctionType", Role::Plain),
    (b"Domain", Role::Plain),
    (b"Range", Role::Plain),
    (b"Size", Role::Plain),
    (b"BitsPerSample", Role::Plain),
    (b"Order", Role::Plain),
    (b"Encode", Role::Plain),
    (b"Decode", Role::Plain),
    (b"C0", Role::Plain),
    (b"C1", Role::Plain),
    (b"N", Role::Plain),
    (b"Functions", Role::Functions),
    (b"Bounds", Role::Plain),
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
        b"DCTDecode" => &[(b"ColorTransform", Role::Plain)],
        b"CCITTFaxDecode" => &[
            (b"K", Role::Plain),
            (b"EndOfLine", Role::Plain),
            (b"EncodedByteAlign", Role::Plain),
            (b"Columns", Role::Plain),
            (b"Rows", Role::Plain),
            (b"EndOfBlock", Role::Plain),
            (b"BlackIs1", Role::Plain),
            (b"DamagedRowsBeforeError", Role::Plain),
        ],
        b"JBIG2Decode" => &[(b"JBIG2Globals", Role::Data)],
        b"FlateDecode" => &[
            (b"Predictor", Role::Plain),
            (b"Colors", Role::Plain),
            (b"BitsPerComponent", Role::Plain),
            (b"Columns", Role::Plain),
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
        if let (Object::Reference(id), true) = (value, role != Role::Plain) {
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
            Role::Plain => self.plain(value, depth)?,
            Role::Resources => self.keyed(value, RESOURCES, depth)?,
            Role::Map(inner) => match value {
                Object::Dictionary(d) => {
                    let mut out = Dictionary::new();
                    for (key, item) in d.iter() {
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
            Role::Font => self.typed(value, b"Font", FONT, depth)?,
            Role::FontDescriptor => self.typed(value, b"FontDescriptor", FONT_DESCRIPTOR, depth)?,
            Role::Encoding => match value {
                Object::Name(_) => Some(value.clone()),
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
                Object::Name(_) => Some(value.clone()),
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
                Object::Name(_) => Some(value.clone()),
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
                        self.plain(&items[1], depth + 1)?,
                    ) {
                        (Some(font), Some(size)) => Some(Object::Array(vec![font, size])),
                        _ => None,
                    }
                }
                _ => None,
            },
            Role::Mask => match value {
                Object::Array(_) => self.plain(value, depth)?,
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

    /// Valores simples, resolvidos em linha. Dicionário e fluxo não são valores simples.
    fn plain(&mut self, value: &'a Object, depth: usize) -> Result<Option<Object>, Rejection> {
        self.step()?;
        if depth > MAX_DEPTH {
            return Err(refuse());
        }
        let (_, value) = self.resolve(value)?;
        Ok(match value {
            Object::Null
            | Object::Boolean(_)
            | Object::Integer(_)
            | Object::Name(_)
            | Object::String(..) => Some(value.clone()),
            Object::Real(r) if r.is_finite() => Some(value.clone()),
            Object::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    match self.plain(item, depth + 1)? {
                        Some(item) => out.push(item),
                        None => return Ok(None),
                    }
                }
                Some(Object::Array(out))
            }
            _ => None,
        })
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

    /// Dicionário de tipo fixo (`/Type` ausente ou igual ao esperado).
    fn typed(
        &mut self,
        value: &'a Object,
        kind: &[u8],
        keys: Keys,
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
        keys: Keys,
        depth: usize,
    ) -> Result<Dictionary, Rejection> {
        let mut out = Dictionary::new();
        for (key, item) in d.iter() {
            self.step()?;
            let Some((_, role)) = keys.iter().find(|(k, _)| *k == key.as_slice()) else {
                continue;
            };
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
                Object::Name(_) => Some(value.clone()),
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
            b"Indexed" | b"I" => &[Role::ColorSpace, Role::Plain, Role::Data],
            b"Separation" => &[Role::Plain, Role::ColorSpace, Role::Function],
            b"DeviceN" => &[
                Role::Plain,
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
                role = Role::Plain;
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
        let raw = image
            && match names.as_slice() {
                [] => true,
                [only] => only == b"FlateDecode" || !general_filter(only),
                _ => false,
            };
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
                dict.set("Filter", Object::Name(only.clone()));
                if let Some(p) = parms[0] {
                    let p = self.filtered(p, image_filter_keys(only), depth + 1)?;
                    if !p.is_empty() {
                        dict.set("DecodeParms", Object::Dictionary(p));
                    }
                }
            }
            s.content.clone()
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
            let decoder = Stream::new(direct, s.content.clone());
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
            dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
            miniz_oxide::deflate::compress_to_vec_zlib(&plain, 6)
        };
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
    rewrite_with(original, cancel, MAX_STEPS)
}

/// [`rewrite`] com orçamento de passos informado (testes usam orçamentos menores).
fn rewrite_with(
    original: &[u8],
    cancel: &AtomicBool,
    max_steps: u64,
) -> Result<Vec<u8>, Rejection> {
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
    let copier = Copier {
        doc: &doc,
        cancel,
        steps: 0,
        max_steps,
        expanded: 0,
        numbers: HashMap::new(),
        slots: Vec::new(),
        queue: VecDeque::new(),
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| copier.run()))
        .unwrap_or_else(|_| Err(refuse()))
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
                out.extend_from_slice(b"\nstream\n");
                out.extend_from_slice(&s.content);
                out.extend_from_slice(b"\nendstream");
            }
            other => value(&mut out, other, 0)?,
        }
        out.extend_from_slice(b"\nendobj\n");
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
            out.push(b'<');
            for b in bytes {
                out.extend_from_slice(format!("{b:02X}").as_bytes());
            }
            out.push(b'>');
        }
        Object::Array(items) => {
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
#[path = "pdf_copy_tests.rs"]
mod tests;
