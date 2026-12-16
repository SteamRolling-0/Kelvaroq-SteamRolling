// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use crate::facts::{Facts, Value};
use crate::schema::{Choice, Data, Error, Form, Int, Record, Shape, VariantTexts, field, variant};

const OFFSET: Shape = Shape::Int(Int::USIZE);
const EQ: &str = "Debug, Clone, Copy, PartialEq, Eq";

const KIND: Choice = Choice {
    path: "crate::settings::Kind",
    doc: "How a field of the settings block stores its value.",
    derives: EQ,
    variants: &[
        variant("bool", Data::Unit, "One byte, 0 or 1."),
        variant("u32", Data::Unit, "A `u32`."),
        variant("i32", Data::Unit, "An `i32`."),
        variant("f32", Data::Unit, "An `f32`."),
    ],
};

const TARGET: Choice = Choice {
    path: "crate::settings::Target",
    doc: "What an option writes: a field of the guest's settings block, or a setting of the engine.",
    derives: EQ,
    variants: &[
        variant(
            "field",
            Data::Named(&[
                field("at", OFFSET, "Offset of the field from the start of the block."),
                field("kind", Shape::Choice(&KIND), "How the field stores its value."),
            ]),
            "A field of the settings block.",
        ),
        variant(
            "upscaler_scale",
            Data::Unit,
            "The render size as a part of the output's, while an upscaler of the engine stands in for the \
             guest's.",
        ),
        variant("render_scale", Data::Unit, "The render size of the custom upscaler mode, from 0.33 to 1."),
        variant("reflex", Data::Unit, "The driver's low latency mode: 0 off, 1 on, 2 on with boost."),
        variant("upscaler", Data::Unit, "The upscaler that runs: 0 the guest's own, 1 DLSS, 2 FSR."),
        variant("sharpening", Data::Unit, "Sharpening of the upscaled picture, from 0 (none) to 1."),
        variant(
            "frame_generation",
            Data::Unit,
            "Pictures generated for each frame of the guest: 0, 1 to 7, or 255 for as many as the display \
             takes.",
        ),
        variant("frame_generator", Data::Unit, "What generates those pictures: 1 DLSS, 2 FSR."),
        variant("texture_detail", Data::Unit, "Levels taken off each streamed texture request, 0 to 2."),
        variant(
            "draw_distance",
            Data::Unit,
            "The title's object detail distance as a part of its own, from 0.5 to 1: its `lod_scale` field, and              the world's LOD scale that field feeds, held there while the title runs.",
        ),
        variant(
            "crowd_density",
            Data::Unit,
            "Pedestrians the title spawns as a part of its own density, from 0.2 to 1: its ambient and scenario              pedestrian densities.",
        ),
        variant(
            "traffic_density",
            Data::Unit,
            "Vehicles the title spawns as a part of its own density, from 0.2 to 1: its moving and parked              vehicle densities.",
        ),
        variant(
            "output_size",
            Data::Named(&[
                field("width_at", OFFSET, "Offset of the width, a `u32`."),
                field("height_at", OFFSET, "Offset of the height, a `u32`."),
            ]),
            "A size held in two fields of the block; its choices are values of [`pack_size`].",
        ),
    ],
};

const TAKES_EFFECT: Choice = Choice {
    path: "crate::settings::TakesEffect",
    doc: "When a change of an option shows.",
    derives: EQ,
    variants: &[
        variant(
            "now",
            Data::Unit,
            "At once: the field is not one the guest restarts for, so its settings manager's set takes the \
             value and the manager's commit applies it at its next update.",
        ),
        variant(
            "reset",
            Data::Unit,
            "Through the guest's frame reset: the field is held back, so the set keeps it in the pending \
             block and asks for a reset. At the next frame boundary the render thread commits the block, \
             gives the alias pool back, runs the 48 callbacks that rebuild targets, pools and passes, and \
             rebuilds the pool. The engine goes through the same set.",
        ),
        variant(
            "start",
            Data::Tuple(&[Shape::Text]),
            "At the next launch, for the reason given: the field's only reader runs once.",
        ),
    ],
};

const OPTION_PAGE: Choice = Choice {
    path: "crate::settings::OptionPage",
    doc: "The menu page, and the section of the settings file, an option sits in.",
    derives: EQ,
    variants: &[
        variant("picture", Data::Unit, "Fields whose effect the guest's code confirms, and the engine's own options."),
        variant("untested", Data::Unit, "Fields the guest reads whose effect on a PC is not checked."),
    ],
};

const OPTION_VALUE: Record = Record {
    form: Form::Struct("crate::settings::OptionValue"),
    doc: "One value an option offers.",
    derives: "Debug, Clone, Copy, PartialEq",
    fields: &[
        field("text", Shape::Text, "Its text in the settings file and the menu."),
        field("value", Shape::Float, "What is stored: converted to the field's [`Kind`], or coded as the [`Target`] says."),
    ],
};

const PLAYER_OPTION: Record = Record {
    form: Form::Struct("crate::settings::PlayerOption"),
    doc: "An option of the settings file and menu.",
    derives: "Debug, Clone, Copy",
    fields: &[
        field("key", Shape::Text, "Its key in the settings file, the engine's name for it."),
        field("page", Shape::Choice(&OPTION_PAGE), "The page and section it sits in."),
        field("label", Shape::Text, "Its label in the menu."),
        field("about", Shape::Text, "What it does, in one line."),
        field("target", Shape::Choice(&TARGET), "What it writes."),
        field("choices", Shape::SliceOf(&Shape::Row(&OPTION_VALUE)), "The values it offers."),
        field("when", Shape::Choice(&TAKES_EFFECT), "When a change shows."),
        field(
            "env",
            Shape::Optional(&Shape::Text),
            "The environment variable that gives the same value, and wins over the file.",
        ),
    ],
};

const DLSS_ELSE_FSR: &str = "DLSS where the card has it, else FSR";

pub const ENGINE_DEFAULTS: VariantTexts = VariantTexts {
    choice: &TARGET,
    method: "describe_engine_default",
    doc: "What the engine picks while the player leaves the option alone, or `None` where the guest's \
          own value stays (the fields of the block).",
    texts: &[
        ("upscaler_scale", "performance"),
        ("render_scale", "75%"),
        ("reflex", "on"),
        ("upscaler", DLSS_ELSE_FSR),
        ("sharpening", "off"),
        ("frame_generation", "off"),
        ("frame_generator", DLSS_ELSE_FSR),
        ("texture_detail", "full"),
        ("draw_distance", "100%"),
        ("crowd_density", "100%"),
        ("traffic_density", "100%"),
    ],
};

pub struct Constant {
    pub name: &'static str,
    pub key: &'static str,
    pub shape: Shape,
    pub doc: &'static str,
}

pub const CONSTANTS: &[Constant] = &[
    Constant {
        name: "SETTINGS_BLOCK_LEN",
        key: "block.len",
        shape: OFFSET,
        doc: "Bytes of the guest's settings block: the structure its settings manager takes and makes \
              current. It holds a profile part at +0x10 and a system part at +0x450, which holds the \
              graphics (+0x460), advanced graphics (+0x4E0) and video (+0x628) parts. Offsets count from \
              the start of the block, as the guest's code does.",
    },
    Constant {
        name: "LEGACY_UI_AT",
        key: "block.legacy_ui_at",
        shape: OFFSET,
        doc: "Offset of the legacy UI byte of the video part. At 1 the UI is laid out on a scene of the \
              legacy UI size, then scaled to the output (the Series S preset); at 0 the scene has the \
              output's size (Series X). The guest copies the byte into its device configuration, and at 1 \
              its UI target setup also makes the legacy surfaces in its pool ([`crate::output`]).",
    },
    Constant {
        name: "LEGACY_UI_SIZE_AT",
        key: "block.legacy_ui_size_at",
        shape: OFFSET,
        doc: "Offset of two `u32`, the width then the height: the UI scene the guest reads instead of the \
              output size while the legacy UI byte is 1.",
    },
    Constant {
        name: "PLAYER_OPTIONS",
        key: "option",
        shape: Shape::Sections(&PLAYER_OPTION, None),
        doc: "The options of the settings file and menu, in file and menu order: the picture page first, \
              with every option that has a `KELVAROQ_*` variable, then the untested page. The video and \
              graphics fields the engine's presentation decides on the host (adapter and output, other \
              resolutions, refresh rate, window, triple buffering) and the HDR fields (the swap chain is \
              not HDR) are not offered.",
    },
];

pub fn check_options(facts: &Facts) -> Result<(), Error> {
    let error = |key: &str, line: usize, message: String| Error {
        file: facts.file.clone(),
        line: Some(line),
        key: key.to_owned(),
        message,
    };
    let block_len = match facts.entries.get("block.len").map(|fact| &fact.value) {
        Some(Value::Int(len)) => *len,
        _ => return Ok(()),
    };
    let mut first_line_of_key: BTreeMap<&str, usize> = BTreeMap::new();
    for (key, fact) in facts.entries.range("option.".to_owned()..).take_while(|(key, _)| key.starts_with("option.")) {
        match (key.rsplit('.').next(), &fact.value) {
            (Some("key"), Value::Text(name)) => {
                if let Some(first) = first_line_of_key.insert(name.as_str(), fact.line) {
                    return Err(error(key, fact.line, format!("the option key {name:?} is already given at line {first}")));
                }
            }
            (Some("target"), Value::List(items)) => {
                let spans: Vec<(i128, i128)> = match items.as_slice() {
                    [Value::Word(word), Value::Int(at), Value::Word(kind)] if word == "field" => {
                        vec![(*at, if kind == "bool" { 1 } else { 4 })]
                    }
                    [Value::Word(word), Value::Int(width), Value::Int(height)] if word == "output_size" => {
                        vec![(*width, 4), (*height, 4)]
                    }
                    _ => Vec::new(),
                };
                if let Some((at, size)) = spans.into_iter().find(|&(at, size)| at + size > block_len) {
                    return Err(error(key, fact.line, format!("{size} bytes at {at:#X} run past the block's {block_len:#X}")));
                }
            }
            _ => {}
        }
    }
    Ok(())
}
