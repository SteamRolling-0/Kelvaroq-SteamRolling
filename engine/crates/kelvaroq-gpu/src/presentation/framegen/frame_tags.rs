// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const MOST: usize = 4;

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameTags<T: Copy + Default> {
    tags: [T; MOST],
    len: usize,
}

impl<T: Copy + Default> FrameTags<T> {
    pub(crate) fn new() -> Self {
        Self {
            tags: [T::default(); MOST],
            len: 0,
        }
    }

    pub(crate) fn push(&mut self, tag: T) {
        self.tags[self.len] = tag;
        self.len += 1;
    }
}

impl<T: Copy + Default, const N: usize> From<[T; N]> for FrameTags<T> {
    fn from(first: [T; N]) -> Self {
        let mut tags = Self::new();
        first.into_iter().for_each(|t| tags.push(t));
        tags
    }
}

impl<T: Copy + Default> std::ops::Deref for FrameTags<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.tags[..self.len]
    }
}

impl<T: Copy + Default> IntoIterator for FrameTags<T> {
    type Item = T;
    type IntoIter = std::iter::Take<std::array::IntoIter<T, MOST>>;

    fn into_iter(self) -> Self::IntoIter {
        self.tags.into_iter().take(self.len)
    }
}
