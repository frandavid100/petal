//! Lo que un archivo tiene y Petal no conservaría al guardarlo.
//!
//! Aquí no hay una lista de lo que el motor sabe hacer: se compara el archivo con lo que se
//! escribiría en su lugar, así que un aviso desaparece solo en cuanto el motor conserva esa parte.
mod old;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

use deckcraft_engine::{
    cmd::file,
    compare,
    model::{Presentation, Shape, ShapeKind},
};
use gtk::gio;
use quick_xml::events::{BytesStart, Event};

use crate::{
    passwords::{self, Password},
    t,
};

/// Más que cualquier parte de una presentación real: un archivo hostil se queda aquí.
const LARGEST_PART: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Slides,
    Objects,
    Tables,
    Charts,
    Diagrams,
    Images,
    Media,
    Embedded,
    Controls,
    Equations,
    Models,
    Ink,
    Animations,
    Transitions,
    Timings,
    Links,
    Comments,
    Sections,
    Shows,
    Fonts,
    Macros,
    Signatures,
    Connections,
    Properties,
    /// El aspecto de algún objeto que sí se conserva.
    Details,
}

impl Part {
    fn text(self) -> &'static str {
        match self {
            Self::Slides => t!("Slides"),
            Self::Objects => t!("Objects on the slides"),
            Self::Tables => t!("Tables"),
            Self::Charts => t!("Charts"),
            Self::Diagrams => t!("SmartArt diagrams"),
            Self::Images => t!("Images"),
            Self::Media => t!("Videos and sounds"),
            Self::Embedded => t!("Embedded files"),
            Self::Controls => t!("Interactive controls"),
            Self::Equations => t!("Equations"),
            Self::Models => t!("3D models"),
            Self::Ink => t!("Ink drawings"),
            Self::Animations => t!("Animations"),
            Self::Transitions => t!("Transitions"),
            Self::Timings => t!("Automatic slide timings"),
            Self::Links => t!("Links"),
            Self::Comments => t!("Comments"),
            Self::Sections => t!("Sections"),
            Self::Shows => t!("Custom shows"),
            Self::Fonts => t!("Embedded fonts"),
            Self::Macros => t!("Macros"),
            Self::Signatures => t!("Digital signature"),
            Self::Connections => t!("Lines attached to other objects"),
            Self::Properties => t!("Title and author"),
            Self::Details => t!("Details of some objects"),
        }
    }

    /// Lo que cuenta un elemento de una diapositiva, un diseño o la propia presentación.
    fn of(element: &BytesStart) -> Option<Self> {
        let has = |key: &str| matches!(element.try_get_attribute(key), Ok(Some(_)));
        Some(match element.local_name().as_ref() {
            b"sldId" if has("r:id") => Self::Slides,
            b"sp" | b"pic" | b"cxnSp" | b"graphicFrame" | b"grpSp" => Self::Objects,
            b"tbl" => Self::Tables,
            b"chart" if has("r:id") => Self::Charts,
            b"relIds" => Self::Diagrams,
            b"blip" if has("r:embed") => Self::Images,
            b"videoFile" | b"audioFile" | b"wavAudioFile" | b"quickTimeFile" | b"snd" => {
                Self::Media
            }
            b"oleObj" => Self::Embedded,
            b"control" => Self::Controls,
            b"oMath" => Self::Equations,
            b"model3d" => Self::Models,
            b"contentPart" => Self::Ink,
            b"cTn" if has("presetID") => Self::Animations,
            b"transition" => Self::Transitions,
            b"hlinkClick" | b"hlinkHover" | b"hlinkMouseOver" => Self::Links,
            b"stCxn" | b"endCxn" => Self::Connections,
            b"cm" => Self::Comments,
            b"section" => Self::Sections,
            b"custShow" => Self::Shows,
            b"embeddedFont" => Self::Fonts,
            _ => return None,
        })
    }
}

fn get(element: &BytesStart, key: &str) -> Vec<u8> {
    let attribute = element.try_get_attribute(key).ok().flatten();
    attribute.map_or(vec![], |a| a.value.to_vec())
}

/// Lo que hace un enlace. Nada si no lleva a ningún sitio.
fn link(element: &BytesStart, targets: &Targets) -> Option<Vec<u8>> {
    let (id, action) = (get(element, "r:id"), get(element, "action"));
    let idle = id.is_empty() && action.is_empty();
    let target = targets.get(&id).cloned().unwrap_or(id);
    (!idle).then(|| [target, action].concat())
}

type Parts = BTreeMap<Part, usize>;

/// Lo que se perdería al guardar encima de `path`, para enseñarlo. Tarda como abrirlo dos veces.
pub async fn lost(path: &Path, password: Option<Password>) -> Vec<String> {
    let path = path.to_path_buf();
    let password = password.map(|p| (*p).clone());
    let lost =
        gio::spawn_blocking(move || compare(&path, password.as_ref().map(|p| p.as_str()))).await;
    // Si no se ha podido saber, se avisa igualmente.
    let lost = lost.ok().flatten().unwrap_or(vec![Part::Details]);
    lost.into_iter().map(|part| part.text().into()).collect()
}

/// Lo que se dice encima de la lista.
pub fn reason() -> &'static str {
    t!("Petal leaves out or changes these parts of the presentation when saving it.")
}

fn compare(path: &Path, password: Option<&str>) -> Option<Vec<Part>> {
    let Ok(bytes) = std::fs::read(path) else {
        // Ya no hay archivo que estropear.
        return Some(vec![]);
    };
    let bytes = passwords::open(bytes, password).ok()?;
    // Un `.ppt` guardado con una versión nueva lleva dentro un tema comprimido: se mira antes.
    let old = old::count(&bytes);
    let same_format = old.is_none();
    let before = old.or_else(|| count(&bytes))?;
    let name = path.to_string_lossy();
    let mut read = file::loaded_file(&name, &bytes).ok()?.doc;
    drop(bytes);
    shorten_clips(&mut read);
    let saved = file::save_bytes(&read, "pptx").ok()?;
    let after = count(&saved)?;
    let left = |part: &Part| after.get(part).copied().unwrap_or(0);
    let lost = before.iter().filter(|(part, n)| **n > left(part));
    let mut lost: Vec<Part> = lost.map(|(part, _)| *part).collect();
    // Lo que se conserva puede volver algo distinto. De un `.ppt` a un `.pptx` siempre cambia cómo
    // está escrito (medidas redondeadas, lo que se hereda), sin que se note: no se avisa de eso.
    if lost.is_empty() && same_format {
        let mut again = file::loaded_file(&name, &saved).ok()?.doc;
        shorten_clips(&mut again);
        compare::align(&read, &mut again);
        if !compare::diff(&read, &again, true, &Default::default()).is_empty() {
            lost.push(Part::Details);
        }
    }
    Some(lost)
}

/// Deja solo el principio de los vídeos y sonidos, que al guardar se copian sin mirarlos: con uno
/// de 400 MB, la comparación ocuparía varias veces eso. Su duración y su tamaño se leen de ellos,
/// así que tampoco cuentan.
fn shorten_clips(doc: &mut Presentation) {
    const START: usize = 64 << 10;
    fn forget(shapes: &mut [Shape]) {
        for shape in shapes {
            match &mut shape.kind {
                ShapeKind::Media(clip) => {
                    (clip.duration_ms, clip.width, clip.height) = (0, 0, 0);
                }
                ShapeKind::Group { children, .. } => forget(children),
                _ => {}
            }
        }
    }
    for item in &mut doc.media {
        let kind = &item.content_type;
        let clip = kind.starts_with("video/") || kind.starts_with("audio/");
        if clip && let Some(start) = item.data.get(..START) {
            item.data = Arc::new(start.to_vec());
        }
    }
    for slide in &mut doc.slides {
        forget(&mut Arc::make_mut(slide).shapes);
    }
    for master in &mut doc.masters {
        let master = Arc::make_mut(master);
        forget(&mut master.shapes);
        for layout in &mut master.layouts {
            forget(&mut layout.shapes);
        }
    }
}

/// Nada si no es un paquete de Office. De los `.ppt` se ocupa `old`.
fn count(bytes: &[u8]) -> Option<Parts> {
    let mut package = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut parts = Parts::new();
    let mut seen = vec![];
    let mut targets = BTreeMap::new();
    for i in 0..package.len() {
        let Ok(entry) = package.by_index(i) else {
            continue;
        };
        let Ok(name) = entry.name() else { continue };
        let name = name.to_ascii_lowercase();
        if name.ends_with("vbaproject.bin") {
            *parts.entry(Part::Macros).or_default() += 1;
        }
        if name.starts_with("_xmlsignatures/") && name.ends_with(".xml") {
            *parts.entry(Part::Signatures).or_default() += 1;
        }
        if name == "docprops/core.xml" {
            let mut xml = String::new();
            if entry.take(LARGEST_PART).read_to_string(&mut xml).is_ok() {
                *parts.entry(Part::Properties).or_default() += named(&xml);
            }
            continue;
        }
        let looked = [
            "ppt/slides/",
            "ppt/slidelayouts/",
            "ppt/slidemasters/",
            "ppt/comments/",
            "ppt/presentation.xml",
        ];
        // Los datos de un diagrama, que Petal guarda en una de estas dos carpetas.
        let diagram = name.starts_with("ppt/diagrams/data") || name.starts_with("ppt/media/");
        if diagram && name.ends_with(".xml") {
            let mut xml = String::new();
            if entry.take(LARGEST_PART).read_to_string(&mut xml).is_ok() {
                *parts.entry(Part::Diagrams).or_default() += boxes(&xml);
            }
        } else if looked.iter().any(|at| name.starts_with(at)) {
            let mut xml = String::new();
            if entry.take(LARGEST_PART).read_to_string(&mut xml).is_err() {
                continue;
            }
            if let Some(part) = name.strip_suffix(".rels") {
                targets.insert(part.replace("_rels/", ""), relations(&xml));
            } else if name.ends_with(".xml") {
                seen.push((name, xml));
            }
        }
    }
    for (name, xml) in seen {
        add(&xml, &targets.remove(&name).unwrap_or_default(), &mut parts);
    }
    Some(parts)
}

/// Si tiene título y si tiene autor.
fn named(xml: &str) -> usize {
    let mut reader = quick_xml::Reader::from_str(xml);
    let (mut inside, mut filled) = (false, 0);
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) => {
                inside = matches!(e.local_name().as_ref(), b"title" | b"creator");
            }
            Event::Text(_) | Event::GeneralRef(_) if inside => {
                filled += 1;
                inside = false;
            }
            Event::End(_) => inside = false,
            Event::Eof => break,
            _ => {}
        }
    }
    filled
}

/// Las casillas de los datos de un diagrama, que llevan sus medidas. Si el motor tuviera que
/// escribir los datos de nuevo, con el texto y poco más, no quedaría ninguna.
fn boxes(xml: &str) -> usize {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut boxes = 0;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let point = e.local_name().as_ref() == b"pt";
                boxes += usize::from(point && get(&e, "type") == b"pres");
            }
            Event::Eof => break,
            _ => {}
        }
    }
    boxes
}

/// Adónde lleva cada relación de una parte.
type Targets = BTreeMap<Vec<u8>, Vec<u8>>;

fn relations(xml: &str) -> Targets {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut targets = Targets::new();
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) | Event::Empty(e) => {
                targets.insert(get(&e, "Id"), get(&e, "Target"));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    targets
}

/// Lo que hay dentro de este elemento no se ve.
fn unseen(name: &[u8]) -> bool {
    matches!(name, b"Fallback" | b"hiddenFill")
}

fn add(xml: &str, targets: &Targets, parts: &mut Parts) {
    let mut reader = quick_xml::Reader::from_str(xml);
    // Lo que va en `mc:Fallback` repite, para programas antiguos, lo que ya se ha contado, y
    // `a14:hiddenFill` es un relleno que se quitó.
    let mut repeated = 0;
    // El mismo enlace en tramos seguidos se guarda en uno solo.
    let mut links = BTreeSet::new();
    // Una transición sin efecto dentro, `<p:transition/>` o abierta y cerrada, no se ve.
    let mut opened = false;
    loop {
        let event = reader.read_event();
        let empty = std::mem::take(&mut opened);
        if let Ok(Event::Start(e) | Event::Empty(e)) = &event
            && repeated == 0
            && e.local_name().as_ref() == b"transition"
            && !get(e, "advTm").is_empty()
        {
            *parts.entry(Part::Timings).or_default() += 1;
        }
        match event {
            Ok(Event::Start(e)) if repeated == 0 && e.local_name().as_ref() == b"transition" => {
                opened = true;
                *parts.entry(Part::Transitions).or_default() += 1;
            }
            Ok(Event::End(e)) if empty && e.local_name().as_ref() == b"transition" => {
                if let Some(count) = parts.get_mut(&Part::Transitions) {
                    *count -= 1;
                }
            }
            Ok(Event::Start(e)) if unseen(e.local_name().as_ref()) => repeated += 1,
            Ok(Event::End(e)) if unseen(e.local_name().as_ref()) => repeated -= 1,
            Ok(Event::Empty(e)) if e.local_name().as_ref() == b"transition" => {}
            Ok(Event::Start(e) | Event::Empty(e)) if repeated == 0 => {
                let part = Part::of(&e);
                let part = part.filter(|part| match part {
                    Part::Links => link(&e, targets).is_some_and(|link| links.insert(link)),
                    // Una imagen que ya faltaba cuando se guardó el archivo.
                    Part::Images => targets
                        .get(&get(&e, "r:embed"))
                        .is_none_or(|target| target != b"NULL"),
                    _ => true,
                });
                if let Some(part) = part {
                    *parts.entry(part).or_default() += 1;
                }
            }
            Ok(Event::Eof) | Err(_) => return,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_does_something_counts() {
        let mut parts = Parts::new();
        let xml = r#"<p:sld><p:transition/><p:pic><a:blip r:embed="rId2"/>
            <a:blip r:embed="rId4"/><a:hlinkClick r:id=""/>
            <a:hlinkClick r:id="rId3"/><a:hlinkClick r:id="rId5"/></p:pic>
            <mc:AlternateContent><mc:Choice><p:contentPart/></mc:Choice>
            <mc:Fallback><p:pic/></mc:Fallback></mc:AlternateContent></p:sld>"#;
        let targets = r#"<Relationship Id="rId4" Target="NULL"/>
            <Relationship Id="rId3" Target="a"/><Relationship Id="rId5" Target="a"/>"#;
        add(xml, &relations(targets), &mut parts);
        let one = [Part::Objects, Part::Images, Part::Ink, Part::Links];
        assert_eq!(parts, one.map(|part| (part, 1)).into());
        // Así las escribe LibreOffice cuando no hay ninguna.
        let count = |xml: &str| {
            let mut parts = Parts::new();
            add(xml, &Targets::new(), &mut parts);
            parts.remove(&Part::Transitions).unwrap_or(0)
        };
        assert_eq!(count(r#"<p:transition spd="slow"></p:transition>"#), 0);
        assert_eq!(count("<p:transition><p:fade/></p:transition>"), 1);
    }

    /// `PETAL_OLD=<lista de .ppt>`: qué avisaría de cada uno, para compararlo con otra lectura.
    #[test]
    #[ignore = "necesita archivos reales"]
    fn old_files_from_a_list() {
        let list = std::fs::read_to_string(std::env::var("PETAL_OLD").unwrap()).unwrap();
        for path in list.lines() {
            let found = old::count(&std::fs::read(path).unwrap());
            println!("{path}\t{found:?}\t{:?}", compare(Path::new(path), None));
        }
    }

    #[test]
    fn a_diagram_written_again_has_no_boxes() {
        let point = |kind: &str| format!(r#"<dgm:pt modelId="1" type="{kind}"><dgm:t/></dgm:pt>"#);
        let (kept, again) = (point("doc") + &point("pres"), point("doc"));
        assert_eq!((boxes(&kept), boxes(&again)), (1, 0));
    }
}
