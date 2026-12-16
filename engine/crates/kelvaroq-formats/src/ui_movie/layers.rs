use std::collections::HashSet;
use std::fmt;

use super::{
    DEFINE_SPRITE, END, LENGTH_FOLLOWS, PLACE_OBJECT, PLACE_OBJECT_2, PLACE_OBJECT_3, SHOW_FRAME,
    SYMBOL_CLASS, UiMovie, le16, tags_in,
};

const DO_ABC: u16 = 82;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Still {
    AnyForm,
    DeclaredFrame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlayered {
    NoAvm2,
    NoClip,
    ControllerTaken,
    NoStillClip(usize),
    ShapeMissing(u16),
    NoFreeId,
    Unreadable,
}

impl fmt::Display for Unlayered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAvm2 => f.write_str("the movie runs no ActionScript 3"),
            Self::NoClip => f.write_str("no clip was asked for"),
            Self::ControllerTaken => {
                f.write_str("the movie already defines the controller's class")
            }
            Self::NoStillClip(asked) => write!(
                f,
                "none of the {asked} clips is one still frame of static placements"
            ),
            Self::ShapeMissing(id) => write!(f, "character {id} is not one shape of every drawing"),
            Self::NoFreeId => f.write_str("no character id is left free"),
            Self::Unreadable => f.write_str("a tag cannot be read or written"),
        }
    }
}

struct CharacterIds {
    used: Vec<bool>,
    next: u16,
}

impl CharacterIds {
    fn new(bytes: &[u8]) -> Self {
        let mut used = vec![false; 1 << 16];
        for pair in bytes.windows(2) {
            used[usize::from(u16::from_le_bytes([pair[0], pair[1]]))] = true;
        }
        Self {
            used,
            next: u16::MAX - 1,
        }
    }

    fn take(&mut self) -> Result<u16, Unlayered> {
        while self.next != 0 {
            let id = self.next;
            self.next -= 1;
            if !self.used[usize::from(id)] {
                return Ok(id);
            }
        }
        Err(Unlayered::NoFreeId)
    }
}

fn tag(out: &mut Vec<u8>, code: u16, body: &[u8]) -> Result<(), Unlayered> {
    out.extend(((code << 6) | LENGTH_FOLLOWS).to_le_bytes());
    out.extend(
        u32::try_from(body.len())
            .map_err(|_| Unlayered::Unreadable)?
            .to_le_bytes(),
    );
    out.extend(body);
    Ok(())
}

fn sprite(out: &mut Vec<u8>, id: u16, controls: &[u8]) -> Result<(), Unlayered> {
    let mut body = id.to_le_bytes().to_vec();
    body.extend(1u16.to_le_bytes());
    body.extend(controls);
    body.extend((SHOW_FRAME << 6).to_le_bytes());
    body.extend(0u16.to_le_bytes());
    tag(out, DEFINE_SPRITE, &body)
}

fn place(controls: &mut Vec<u8>, id: u16, depth: u16) -> Result<(), Unlayered> {
    let mut body = vec![6];
    body.extend(depth.to_le_bytes());
    body.extend(id.to_le_bytes());
    body.push(0);
    tag(controls, PLACE_OBJECT_2, &body)
}

struct Placement<'a> {
    code: u16,
    body: &'a [u8],
    id_at: usize,
}

fn still(body: &[u8], rule: Still) -> Option<Vec<Placement<'_>>> {
    let frames = le16(body, 2).ok()?;
    let tags = tags_in(body, 4, body.len()).ok()?;
    let [rest @ .., end] = tags.as_slice() else {
        return None;
    };
    if end.code != END || !end.body.is_empty() || end.body.end != body.len() {
        return None;
    }
    let shown = rest
        .last()
        .is_some_and(|last| last.code == SHOW_FRAME && last.body.is_empty());
    let places = if shown { &rest[..rest.len() - 1] } else { rest };
    let declared = match rule {
        Still::AnyForm => frames <= 1,
        Still::DeclaredFrame => frames == 1 && shown,
    };
    if !declared || places.is_empty() {
        return None;
    }
    places
        .iter()
        .map(|p| {
            let data = &body[p.body.clone()];
            let at = match p.code {
                PLACE_OBJECT => 0,
                PLACE_OBJECT_2 if data.first()? & !0x0c == 2 => 3,
                PLACE_OBJECT_3 if data.first()? & !0x0c == 2 && data.get(1) == Some(&0) => 4,
                _ => return None,
            };
            le16(data, at).ok()?;
            Some(Placement {
                code: p.code,
                body: data,
                id_at: at,
            })
        })
        .collect()
}

fn drawing(
    out: &mut Vec<u8>,
    placements: &[Placement<'_>],
    skin: &UiMovie<'_>,
    ids: &mut CharacterIds,
    original: bool,
) -> Result<u16, Unlayered> {
    let mut controls = Vec::new();
    for p in placements {
        let mut body = p.body.to_vec();
        let id = le16(&body, p.id_at).map_err(|_| Unlayered::Unreadable)?;
        if !original {
            let Some([index]) = skin.shapes.get(&id).map(Vec::as_slice) else {
                return Err(Unlayered::ShapeMissing(id));
            };
            let shape = &skin.tags[*index];
            let mut definition = skin.bytes[shape.body.clone()].to_vec();
            let fresh = ids.take()?.to_le_bytes();
            definition
                .get_mut(..2)
                .ok_or(Unlayered::Unreadable)?
                .copy_from_slice(&fresh);
            tag(out, shape.code, &definition)?;
            body[p.id_at..p.id_at + 2].copy_from_slice(&fresh);
        }
        tag(&mut controls, p.code, &body)?;
    }
    let id = ids.take()?;
    sprite(out, id, &controls)?;
    Ok(id)
}

impl UiMovie<'_> {
    pub fn with_layers(
        &self,
        clips: &[u16],
        keyboard: &UiMovie<'_>,
        pad: &UiMovie<'_>,
        controller: &str,
        abc: &[u8],
        rule: Still,
    ) -> Result<(Vec<u8>, usize), Unlayered> {
        const FILE_ATTRIBUTES: u16 = 69;
        let avm2 = self.bodies(FILE_ATTRIBUTES).next().map_or_else(
            || self.tags.iter().any(|t| t.code == DO_ABC),
            |flags| flags.first().is_some_and(|f| f & 8 != 0),
        );
        if !avm2 {
            return Err(Unlayered::NoAvm2);
        }
        if clips.is_empty() {
            return Err(Unlayered::NoClip);
        }
        let names = self.class_names().map_err(|_| Unlayered::Unreadable)?;
        if names.iter().any(|(_, name)| *name == controller.as_bytes()) {
            return Err(Unlayered::ControllerTaken);
        }
        let mut eligible: HashSet<_> = clips.iter().copied().collect();
        let mut ids = CharacterIds::new(self.bytes);
        let listener = ids.take()?;
        let mut count = 0;
        let mut out = self.bytes[..self.first_tag].to_vec();
        for entry in &self.tags {
            let body = &self.bytes[entry.body.clone()];
            let clip = if entry.code == DEFINE_SPRITE {
                Some(le16(body, 0).map_err(|_| Unlayered::Unreadable)?)
            } else {
                None
            };
            let Some((id, placements)) = clip
                .filter(|id| eligible.remove(id))
                .and_then(|id| Some((id, still(body, rule)?)))
            else {
                out.extend(&self.bytes[entry.at..entry.body.end]);
                continue;
            };
            if count == 0 {
                let mut script = vec![1, 0, 0, 0, 0];
                script.extend(abc);
                tag(&mut out, DO_ABC, &script)?;
                sprite(&mut out, listener, &[])?;
                let mut symbol = 1u16.to_le_bytes().to_vec();
                symbol.extend(listener.to_le_bytes());
                symbol.extend(controller.as_bytes());
                symbol.push(0);
                tag(&mut out, SYMBOL_CLASS, &symbol)?;
            }
            let mut layers = Vec::new();
            for (depth, skin) in [(1, self), (2, keyboard), (3, pad)] {
                let picture = drawing(&mut out, &placements, skin, &mut ids, depth == 1)?;
                place(&mut layers, picture, depth)?;
            }
            place(&mut layers, listener, 4)?;
            let group = ids.take()?;
            sprite(&mut out, group, &layers)?;
            let mut content = Vec::new();
            place(&mut content, group, 1)?;
            sprite(&mut out, id, &content)?;
            count += 1;
        }
        if count == 0 {
            return Err(Unlayered::NoStillClip(clips.len()));
        }
        let last = self.tags.last().ok_or(Unlayered::Unreadable)?;
        out.extend(&self.bytes[last.body.end..]);
        let length = u32::try_from(out.len()).map_err(|_| Unlayered::Unreadable)?;
        out[4..8].copy_from_slice(&length.to_le_bytes());
        Ok((out, count))
    }
}
