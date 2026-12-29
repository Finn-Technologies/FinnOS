//! Compare released, tightly packed ABGR slots in buffer coordinates.
//! One conservative rectangle per slot is enough to bring it up to date
//! before the renderer reuses its last frame. No extra window copy is kept.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Damage {
    // Horizontal bounds are byte offsets. Bottom and right are exclusive.
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Damage {
    pub(super) fn full(stride: usize, height: usize) -> Self {
        Self {
            left: 0,
            top: 0,
            right: stride,
            bottom: height,
        }
    }

    pub(super) fn empty(self) -> bool {
        self.right == 0
    }

    pub(super) fn include(&mut self, other: Self) {
        if other.empty() {
            return;
        }
        if self.empty() {
            *self = other;
            return;
        }
        self.left = self.left.min(other.left);
        self.top = self.top.min(other.top);
        self.right = self.right.max(other.right);
        self.bottom = self.bottom.max(other.bottom);
    }

    /// The surface has already checked that stride and height fit i32.
    pub(super) fn pixels(self) -> Option<(i32, i32, i32, i32)> {
        (!self.empty()).then(|| {
            (
                (self.left / 4) as i32,
                self.top as i32,
                ((self.right - self.left) / 4) as i32,
                (self.bottom - self.top) as i32,
            )
        })
    }

    pub(super) fn restore(self, slot: &mut [u8], last: &[u8], stride: usize) {
        if self.empty() {
            return;
        }
        debug_assert_eq!(slot.len(), last.len());
        if self.left == 0 && self.right == stride {
            let bytes = self.top * stride..self.bottom * stride;
            slot[bytes.clone()].copy_from_slice(&last[bytes]);
            return;
        }
        for row in self.top..self.bottom {
            let bytes = row * stride + self.left..row * stride + self.right;
            slot[bytes.clone()].copy_from_slice(&last[bytes]);
        }
    }

    pub(super) fn update(slot: &mut [u8], new: &[u8], stride: usize) -> Self {
        debug_assert_eq!(slot.len(), new.len());
        debug_assert_eq!(slot.len() % stride, 0);
        debug_assert_eq!(stride % 4, 0);
        let mut damage = Self::default();
        for (y, (a, b)) in slot
            .chunks_exact_mut(stride)
            .zip(new.chunks_exact(stride))
            .enumerate()
        {
            if a == b {
                continue;
            }
            // Count matching 16-pixel blocks from each end. Since the
            // row differs, these runs cannot overlap, even on odd widths.
            const BLOCK: usize = 64;
            let left = a
                .as_chunks::<BLOCK>()
                .0
                .iter()
                .zip(b.as_chunks::<BLOCK>().0)
                .take_while(|(p, q)| p == q)
                .count()
                * BLOCK;
            let right = stride
                - a.as_rchunks::<BLOCK>()
                    .1
                    .iter()
                    .zip(b.as_rchunks::<BLOCK>().1)
                    .rev()
                    .take_while(|(p, q)| p == q)
                    .count()
                    * BLOCK;
            a[left..right].copy_from_slice(&b[left..right]);
            damage.include(Self {
                left,
                top: y,
                right,
                bottom: y + 1,
            });
        }
        damage
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repaint(screen: &mut [u8], src: &[u8], d: Damage, w: usize) {
        if let Some((x, y, width, height)) = d.pixels() {
            assert!(x >= 0 && y >= 0 && width > 0 && height > 0 && x + width <= w as i32);
            for row in y..y + height {
                let start = 4 * (row as usize * w + x as usize);
                let span = start..start + 4 * width as usize;
                screen[span.clone()].copy_from_slice(&src[span]);
            }
        }
    }

    #[test]
    fn damage_covers_channel_changes_at_every_scanline_alignment() {
        for w in 1..=70 {
            let stride = 4 * w;
            let mut slot = vec![73u8; stride * 3];
            let mut screen = slot.clone();
            let mut frame = slot.clone();
            assert!(Damage::update(&mut slot, &frame, stride).empty());
            for at in 0..frame.len() {
                frame[at] ^= 1;
                let d = Damage::update(&mut slot, &frame, stride);
                assert_eq!(slot, frame);
                let (x, y, width, height) = d.pixels().unwrap();
                assert_eq!((y, height), ((at / stride) as i32, 1));
                let col = ((at % stride) / 4) as i32;
                assert!(x <= col && x + width > col && width < 32);
                repaint(&mut screen, &slot, d, w);
                assert_eq!(screen, frame);
            }
        }
    }

    #[test]
    fn stale_slots_recover_all_changes_since_their_last_commit() {
        let (w, h) = (137, 23);
        let stride = w * 4;
        let mut last = vec![0; stride * h];
        let mut screen = last.clone();
        let mut slots = vec![(vec![0x81; last.len()], Damage::full(stride, h)); 4];
        let mut next = last.clone();
        // Two rapid changes in different places, repeated frames, reuse
        // out of order, and a slot retained for several commits.
        for turn in 0..96 {
            let i = [0, 1, 1, 2, 0, 3, 1, 2][turn % 8];
            let (slot, lag) = &mut slots[i];
            lag.restore(slot, &last, stride);
            assert_eq!(*slot, last);
            if turn % 7 != 4 {
                let n = next.len();
                for index in [turn * 113 % n, (n - 1) - (turn * 17 % n)] {
                    next[index] ^= 0x2f;
                }
            }
            let damage = Damage::update(slot, &next, stride);
            assert_eq!(*slot, next);
            assert_eq!(damage.empty(), turn % 7 == 4);
            repaint(&mut screen, slot, damage, w);
            assert_eq!(screen, next);
            for (k, (_, pending)) in slots.iter_mut().enumerate() {
                if k == i {
                    *pending = Damage::default()
                } else {
                    pending.include(damage)
                }
            }
            last.copy_from_slice(&next);
        }
    }
}
