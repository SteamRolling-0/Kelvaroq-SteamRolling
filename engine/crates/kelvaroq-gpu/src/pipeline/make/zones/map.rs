use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub(super) struct Cell(pub [i16; 3]);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct View {
    pub cell: Cell,
    pub fast: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Ring {
    Near,
    Far,
}

impl Cell {
    pub fn from_position([x, y, z]: [f32; 3]) -> Option<Self> {
        let grid = [(x / 25.).floor(), (y / 25.).floor(), (z / 8.).floor()];
        grid.iter()
            .all(|&n| (i16::MIN as f32..=i16::MAX as f32).contains(&n))
            .then(|| Self(grid.map(|n| n as i16)))
    }

    fn distance_squared(self, other: Self) -> u64 {
        let [dx, dy, dz] = std::array::from_fn(|i| u64::from(self.0[i].abs_diff(other.0[i])));
        (dx * dx + dy * dy) * 625 + dz * dz * 64
    }
}

impl View {
    pub fn rank(self, cell: Cell) -> Option<(Ring, u64)> {
        let d = self.cell.distance_squared(cell);
        let radius: u64 = if self.fast { 100 } else { 50 };
        let ring = if d <= radius * radius {
            Ring::Near
        } else if d <= 4 * radius * radius {
            Ring::Far
        } else {
            return None;
        };
        Some((ring, d))
    }

    pub fn distant(self, cell: Cell) -> bool {
        self.cell.distance_squared(cell) > if self.fast { 400 * 400 } else { 300 * 300 }
    }

    fn pack(self) -> u64 {
        let [x, y, z] = self.cell.0.map(|n| u64::from(n as u16));
        x | y << 16 | z << 32 | u64::from(self.fast) << 48 | 1 << 49
    }

    fn unpack(bits: u64) -> Option<Self> {
        (bits != 0).then(|| Self {
            cell: Cell([0, 16, 32].map(|shift| (bits >> shift) as i16)),
            fast: bits & (1 << 48) != 0,
        })
    }
}

#[derive(Default)]
pub(super) struct Motion {
    last: Option<(u64, [f32; 3])>,
    fast_until: u64,
}

impl Motion {
    pub fn sample(&mut self, now: u64, position: Option<[f32; 3]>) -> Option<View> {
        let Some((point, cell)) = position.and_then(|p| Some((p, Cell::from_position(p)?))) else {
            *self = Self::default();
            return None;
        };
        if let Some((at, before)) = self.last {
            let dt = now.saturating_sub(at);
            if dt >= 100 {
                let d2 = (0..3).map(|i| (point[i] - before[i]).powi(2)).sum::<f32>();
                let speed = d2.sqrt() * 1000. / dt as f32;
                if dt <= 1000 && (12.0..=120.0).contains(&speed) {
                    self.fast_until = now + 1500;
                } else if speed > 120.0 || dt > 1000 {
                    self.fast_until = 0;
                }
                self.last = Some((now, point));
            }
        } else {
            self.last = Some((now, point));
        }
        Some(View {
            cell,
            fast: now < self.fast_until,
        })
    }
}

static CURRENT: AtomicU64 = AtomicU64::new(0);

pub(super) fn publish(position: Option<[f32; 3]>) {
    static MOTION: Mutex<Motion> = Mutex::new(Motion {
        last: None,
        fast_until: 0,
    });
    if let Ok(mut motion) = MOTION.try_lock() {
        let view = motion.sample(crate::host::now_ms(), position);
        CURRENT.store(view.map_or(0, View::pack), Relaxed);
    }
}

pub(super) fn current() -> Option<View> {
    View::unpack(CURRENT.load(Relaxed))
}
