// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const DRIVER_ID_BIT: u64 = 1 << 31;

const DRIVER_MARK: char = '*';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub id: u64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served {
    pub version: String,
    pub from_driver: bool,
    pub running: bool,
}

impl Offered {
    pub fn from_driver(&self) -> bool {
        self.name.trim_end().ends_with(DRIVER_MARK) || self.id & DRIVER_ID_BIT != 0
    }

    pub fn label(&self) -> String {
        self.name
            .trim_end()
            .trim_end_matches(DRIVER_MARK)
            .trim_end()
            .to_owned()
    }

    pub fn number(&self) -> Option<[u32; 3]> {
        let token = self
            .name
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .find(|t| t.starts_with(|c: char| c.is_ascii_digit()))?;
        let mut parts = token
            .split('.')
            .filter(|p| !p.is_empty())
            .map(str::parse::<u32>);
        let mut number = [0; 3];
        for slot in &mut number {
            match parts.next() {
                Some(Ok(n)) => *slot = n,
                Some(Err(_)) => return None,
                None => break,
            }
        }
        Some(number)
    }

    fn rank(&self) -> ([u32; 3], u64) {
        (self.number().unwrap_or_default(), self.id & !DRIVER_ID_BIT)
    }

    pub fn served(&self, running: bool) -> Served {
        Served {
            version: self.label(),
            from_driver: self.from_driver(),
            running,
        }
    }
}

pub fn selected(offered: &[Offered]) -> Option<&Offered> {
    let newest = |driver: bool| {
        offered
            .iter()
            .filter(|o| o.from_driver() == driver)
            .max_by_key(|o| o.rank())
    };
    match (newest(false), newest(true)) {
        (Some(shipped), Some(driver)) if driver.rank() > shipped.rank() => Some(driver),
        (Some(shipped), _) => Some(shipped),
        (None, driver) => driver,
    }
}

pub const FSR4_NOT_OFFERED: &str = "not_offered";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fsr4 {
    pub offered: bool,
    pub served: Option<String>,
    pub reason_id: Option<&'static str>,
}

pub fn fsr4(offered: &[Offered], running: Option<&Offered>) -> Fsr4 {
    let four = |o: &Offered| o.number().is_some_and(|[major, ..]| major >= 4);
    let served = running.or_else(|| selected(offered));
    let is_offered = offered.iter().any(four) || served.is_some_and(four);
    Fsr4 {
        offered: is_offered,
        served: served.map(|o| {
            o.number()
                .map_or_else(|| o.label(), |[a, b, c]| format!("{a}.{b}.{c}"))
        }),
        reason_id: (served.is_some() && !is_offered).then_some(FSR4_NOT_OFFERED),
    }
}
