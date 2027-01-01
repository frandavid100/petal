//! Lo que tiene un `.ppt` de PowerPoint 97 a 2003, leído aparte del motor: si el motor no lee algo,
//! comparar lo que ha leído con lo que guarda no lo descubre. Según [MS-PPT], [MS-ODRAW] y
//! [MS-OLEPS], que son públicos. Solo cuenta; lo estropeado no suma.
use std::collections::{BTreeMap, BTreeSet};

use craft_cfb::CompoundFile;

use super::{Part, Parts};

/// Los grupos van unos dentro de otros; más que esto no lo hace nadie.
const DEEPEST: usize = 32;

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

#[derive(Clone, Copy)]
struct Record<'a> {
    kind: u16,
    instance: u16,
    /// Lleva otros registros dentro.
    container: bool,
    data: &'a [u8],
}

impl<'a> Record<'a> {
    fn at(data: &'a [u8], at: usize) -> Option<Self> {
        let (head, kind) = (u16_at(data, at)?, u16_at(data, at.checked_add(2)?)?);
        let start = at.checked_add(8)?;
        let end = start
            .saturating_add(u32_at(data, at + 4)? as usize)
            .min(data.len());
        Some(Self {
            kind,
            instance: head >> 4,
            container: head & 0xF == 0xF,
            data: data.get(start..end)?,
        })
    }

    fn inside(self) -> impl Iterator<Item = Self> {
        records(if self.container { self.data } else { &[] })
    }

    fn child(self, kind: u16) -> Option<Self> {
        self.inside().find(|r| r.kind == kind)
    }

    /// Todo lo que lleva dentro, a cualquier profundidad.
    fn each(self, depth: usize, see: &mut dyn FnMut(Self)) {
        for record in self.inside().take_while(|_| depth < DEEPEST) {
            see(record);
            record.each(depth + 1, see);
        }
    }

    fn string(self) -> String {
        let units = self
            .data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]));
        String::from_utf16_lossy(&units.take_while(|u| *u != 0).collect::<Vec<_>>())
    }

    /// Lo que añadieron las versiones nuevas de PowerPoint, guardado bajo un nombre.
    fn tag(self, name: &str) -> Option<impl Iterator<Item = Self>> {
        let tags = self.child(0x1388)?;
        let tag = tags
            .inside()
            .find(|t| t.child(0x0FBA).is_some_and(|n| n.string() == name))?;
        Some(records(tag.child(0x138B)?.data))
    }
}

fn records(data: &[u8]) -> impl Iterator<Item = Record<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let record = Record::at(data, at)?;
        at += 8 + record.data.len();
        Some(record)
    })
}

/// Dónde está cada objeto, y cuál es la presentación. Cada guardado rápido añadía los suyos.
fn objects(stream: &[u8], user: &[u8]) -> Option<(BTreeMap<u32, usize>, u32)> {
    let mut places = BTreeMap::new();
    let (mut at, mut document, mut seen) = (u32_at(user, 16)? as usize, None, BTreeSet::new());
    while seen.insert(at) {
        let Some(edit) = Record::at(stream, at).filter(|r| r.kind == 0x0FF5) else {
            break;
        };
        document = document.or(u32_at(edit.data, 16));
        let list = Record::at(stream, u32_at(edit.data, 12)? as usize)?;
        let mut words = list
            .data
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        while let Some(head) = words.next() {
            for (i, place) in words.by_ref().take((head >> 20) as usize).enumerate() {
                let id = (head & 0xF_FFFF) + i as u32;
                places.entry(id).or_insert(place as usize);
            }
        }
        match u32_at(edit.data, 8)? as usize {
            0 => break,
            before => at = before,
        }
    }
    Some((places, document?))
}

/// Nada si no es un `.ppt` o no se entiende.
pub fn count(bytes: &[u8]) -> Option<Parts> {
    let file = CompoundFile::open(bytes).ok()?;
    let stream = file.read_path("PowerPoint Document").ok()?;
    let (places, document) = objects(&stream, &file.read_path("Current User").ok()?)?;
    let object = |id: u32| Record::at(&stream, *places.get(&id)?);
    let document = object(document).filter(|r| r.kind == 0x03E8)?;

    let mut parts = Parts::new();
    let mut add = |part, n: usize| {
        if n > 0 {
            *parts.entry(part).or_default() += n;
        }
    };
    let external = External::new(document, &|id| places.contains_key(&id));
    let names = |kind| document.child(kind).into_iter().flat_map(Record::inside);
    add(
        Part::Shows,
        names(0x0410).filter(|r| r.kind == 0x0411).count(),
    );
    let mut fonts = 0;
    if let Some(environment) = document.child(0x03F2) {
        environment.each(0, &mut |r| fonts += usize::from(r.kind == 0x0FB8));
    }
    add(Part::Fonts, usize::from(fonts > 0));
    let macros = names(0x07D0)
        .filter_map(|r| (r.kind == 0x03FF).then(|| r.child(0x0400))?)
        .any(|r| u32_at(r.data, 4) == Some(1));
    add(Part::Macros, macros.into());
    let summary = file.read_path("\u{5}SummaryInformation");
    add(
        Part::Properties,
        summary.map_or(0, |data| named(&data).unwrap_or(0)),
    );

    let lists = document.inside().filter(|r| r.kind == 0x0FF0);
    let mut seen = BTreeSet::new();
    for listed in lists.filter(|r| r.instance == 0).flat_map(Record::inside) {
        let id = u32_at(listed.data, 0).filter(|_| listed.kind == 0x03F3);
        let Some(slide) = id.filter(|id| seen.insert(*id)).and_then(object) else {
            continue;
        };
        add(Part::Slides, 1);
        slide_parts(slide, &external, &mut add);
    }
    Some(parts)
}

/// Los archivos incrustados, los vídeos y los sonidos, que las formas nombran por su número.
struct External {
    kinds: BTreeMap<u32, Part>,
    /// Los sonidos cortos que lleva el archivo.
    sounds: BTreeSet<u32>,
}

impl External {
    fn new(document: Record, exists: &dyn Fn(u32) -> bool) -> Self {
        let mut kinds = BTreeMap::new();
        for entry in document.child(0x0409).into_iter().flat_map(Record::inside) {
            let object = entry.child(0x0FC3).map(|r| r.data).unwrap_or_default();
            let data = u32_at(object, 16).is_some_and(exists);
            let (id, part) = match entry.kind {
                // Incrustado, vinculado a otro archivo, y un botón o una casilla.
                0x0FCC | 0x0FCE if data => (u32_at(object, 8), Part::Embedded),
                0x0FEE if data => (u32_at(object, 8), Part::Controls),
                0x1005..=0x1007 | 0x100D..=0x1010 => {
                    let mut id = None;
                    entry.each(0, &mut |r| {
                        id = id.or((r.kind == 0x1004).then(|| u32_at(r.data, 0)).flatten());
                    });
                    (id, Part::Media)
                }
                _ => continue,
            };
            if let Some(id) = id {
                kinds.insert(id, part);
            }
        }
        let sounds = document.child(0x07E4).into_iter().flat_map(Record::inside);
        let sounds = sounds.filter(|s| s.child(0x07E7).is_some_and(|d| !d.data.is_empty()));
        let number = |s: Record| {
            let name = s.inside().find(|r| r.kind == 0x0FBA && r.instance == 2)?;
            name.string().parse().ok()
        };
        Self {
            kinds,
            sounds: sounds.filter_map(number).collect(),
        }
    }
}

fn slide_parts(slide: Record, external: &External, add: &mut dyn FnMut(Part, usize)) {
    if let Some(info) = slide.child(0x03F9).map(|r| r.data)
        && let (Some(sound), Some(how), Some(flags)) =
            (u32_at(info, 4), u16_at(info, 8), u16_at(info, 10))
    {
        // El efecto 0 es un corte: solo se nota si pasa por negro.
        add(Part::Transitions, usize::from(how >> 8 != 0 || how == 1));
        add(Part::Timings, usize::from(flags & 0x0400 != 0));
        let heard = flags & 0x0010 != 0 && external.sounds.contains(&sound);
        add(Part::Media, heard.into());
    }
    let mut effects = 0;
    for record in slide.tag("___PPT10").into_iter().flatten() {
        add(Part::Comments, usize::from(record.kind == 0x2EE0));
        if record.kind == 0xF144 {
            // La clase de efecto: entrada, salida, énfasis…
            record.each(0, &mut |r| {
                effects += usize::from(r.kind == 0xF142 && r.instance == 0x0B);
            });
        }
    }
    let Some(drawing) = slide.child(0x040C).and_then(|d| d.child(0xF002)) else {
        return;
    };
    drawing.each(0, &mut |r| match r.kind {
        0xF004 => shape(r, external, add),
        // Un extremo de una línea, enganchado a una forma.
        0xF012 => {
            let ends = [4, 8].map(|at| u32_at(r.data, at).unwrap_or(0));
            add(Part::Connections, ends.iter().filter(|e| **e != 0).count());
        }
        _ => {}
    });
    // PowerPoint 97 y 2000 apuntaban el efecto en la propia forma, y un grupo, en la primera de las
    // suyas. Lo que guardan las demás es de antes de agruparlas, y no se ve.
    let older = drawing.child(0xF003).into_iter().flat_map(Record::inside);
    let older = older.filter_map(|r| match r.kind {
        0xF003 => r.child(0xF004),
        _ => Some(r),
    });
    let older = older.filter(|r| r.kind == 0xF004 && animated(*r)).count();
    add(Part::Animations, if effects > 0 { effects } else { older });
}

fn deleted(shape: Record) -> bool {
    let flags = shape.child(0xF00A).and_then(|r| u32_at(r.data, 4));
    flags.is_none_or(|flags| flags & 8 != 0)
}

/// Si tiene un efecto antiguo. Una forma puede guardar los datos de uno que se le quitó.
fn animated(shape: Record) -> bool {
    let effect = || shape.child(0xF011)?.child(0x1014)?.child(0x0FF1);
    !deleted(shape) && effect().is_some_and(|e| e.data.get(20).is_some_and(|build| *build != 0))
}

/// Cuenta lo de una forma.
fn shape(shape: Record, external: &External, add: &mut dyn FnMut(Part, usize)) {
    if deleted(shape) {
        return;
    }
    // Las propiedades con un valor suelto: las demás guardan aquí lo que miden.
    let options = shape
        .inside()
        .filter(|r| matches!(r.kind, 0xF00B | 0xF121 | 0xF122));
    for option in options.flat_map(|r| r.data.chunks_exact(6).take(r.instance.into())) {
        let value = u32_at(option, 2).unwrap_or(0);
        match u16_at(option, 0) {
            Some(0x039F) => add(Part::Tables, usize::from(value & 1 != 0)),
            Some(0x4104) => add(Part::Images, usize::from(value != 0)),
            _ => {}
        }
    }
    for record in records(shape.child(0xF011).map_or(&[], |r| r.data)) {
        if record.kind == 0x0BC1
            && let Some(part) = u32_at(record.data, 0).and_then(|id| external.kinds.get(&id))
        {
            add(*part, 1);
        }
    }
}

/// Si tiene título y si tiene autor.
fn named(summary: &[u8]) -> Option<usize> {
    let section = summary.get(u32_at(summary, 44)? as usize..)?;
    let properties = section.get(8..)?.chunks_exact(8);
    let properties = properties.take(u32_at(section, 4)?.min(1000) as usize);
    let filled = properties.filter(|entry| {
        let text = |at: usize| {
            let first = u16_at(section, at.checked_add(8)?)?;
            let wide = u32_at(section, at)? == 31;
            let length = u32_at(section, at + 4)?;
            Some(length > 1 && if wide { first } else { first & 0xFF } != 0)
        };
        matches!(u32_at(entry, 0), Some(2 | 4))
            && u32_at(entry, 4).and_then(|at| text(at as usize)) == Some(true)
    });
    Some(filled.count())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(container: bool, instance: u16, kind: u16, data: &[u8]) -> Vec<u8> {
        let head = instance << 4 | if container { 0xF } else { 0 };
        let size = (data.len() as u32).to_le_bytes();
        [&head.to_le_bytes()[..], &kind.to_le_bytes(), &size, data].concat()
    }

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn what_the_engine_does_not_read_is_counted() {
        let atom = |kind, data: &[u8]| record(false, 0, kind, data);
        let inside = |kind, data: &[Vec<u8>]| record(true, 0, kind, &data.concat());
        let name: Vec<u8> = "___PPT10"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        // Un fundido y paso automático a los cinco segundos.
        let mut show = words(&[5000, 0]);
        show.extend([0, 6, 0, 4, 1, 0, 0, 0]);
        let comment = inside(0x2EE0, &[]);
        let tag = inside(0x138A, &[atom(0x0FBA, &name), atom(0x138B, &comment)]);
        let shape = |flags: u32| {
            let table = [0x9F, 0x03, 1, 0, 0, 0];
            let options = record(false, 1, 0xF122, &table);
            inside(0xF004, &[atom(0xF00A, &words(&[1, flags])), options])
        };
        // La segunda tabla está borrada.
        let drawing = inside(0xF002, &[inside(0xF003, &[shape(1), shape(9)])]);
        let slide = inside(
            0x03EE,
            &[
                atom(0x03F9, &show),
                inside(0x040C, &[drawing]),
                inside(0x1388, &[tag]),
            ],
        );
        let macros = inside(0x03FF, &[atom(0x0400, &words(&[9, 1, 2]))]);
        // La diapositiva, el objeto 2, se nombra dos veces, como en un archivo estropeado.
        let listed = atom(0x03F3, &words(&[2, 0, 0, 256, 0]));
        let document = inside(
            0x03E8,
            &[
                inside(0x07D0, &[macros]),
                inside(0x0FF0, &[listed.clone(), listed]),
            ],
        );
        let (second, places) = (document.len(), document.len() + slide.len());
        let list = atom(0x1772, &words(&[2 << 20 | 1, 0, second as u32]));
        let edit = atom(0x0FF5, &words(&[0, 0, 0, places as u32, 1, 2, 0]));
        let end = places + list.len();
        let stream = [document, slide, list, edit].concat();
        let user = atom(0x0FF6, &words(&[20, 0xE391_C05F, end as u32]));
        let file = craft_cfb::write_streams(
            craft_cfb::Version::V3,
            &[("PowerPoint Document", &stream), ("Current User", &user)],
        )
        .unwrap();
        let one = [
            Part::Slides,
            Part::Tables,
            Part::Transitions,
            Part::Timings,
            Part::Comments,
            Part::Macros,
        ];
        assert_eq!(count(&file), Some(one.map(|part| (part, 1)).into()));
        // Cortado por cualquier sitio, no falla.
        for end in (0..stream.len()).step_by(7) {
            let streams: [(&str, &[u8]); 2] = [
                ("PowerPoint Document", &stream[..end]),
                ("Current User", &user),
            ];
            count(&craft_cfb::write_streams(craft_cfb::Version::V3, &streams).unwrap());
        }
    }
}
