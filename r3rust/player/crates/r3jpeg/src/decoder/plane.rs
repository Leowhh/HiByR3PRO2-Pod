//! One progressive JPEG component, exact signed coefficients.
//!
//! Entropy decoding walks a component in MCU strips, including when the
//! scan supplies just one sample row at a time. Keep only the current strip
//! expanded. Each archived group of sixteen words has a presence mask
//! followed by its non-zero values, in natural order. Dense strips use the
//! original uncompressed representation. The IDCT and all refinement scans
//! see the original 64 signed coefficients, including high frequencies.
use std::mem;

pub(super) struct Plane {
    pub(super) data: Vec<i16>,
    strips: Vec<Box<[i16]>>,
    resident: Option<usize>,
    scratch: Vec<i16>,
}

impl Plane {
    pub(super) fn new(words: usize, stride: usize, compact: bool) -> Self {
        // Bound the extra working row on extreme aspect ratios. The caller
        // keeps the normal area/size limits even when packing is enabled.
        let sparse = compact
            && words >= 128 * 1024
            && stride > 0
            && stride <= 65536
            && stride % 64 == 0
            && words % stride == 0
            && words / stride >= 16;
        let size = if sparse { stride } else { words };
        Self {
            data: vec![0; size],
            strips: if sparse {
                vec![Box::default(); words / stride]
            } else {
                Vec::new()
            },
            resident: None,
            scratch: Vec::with_capacity(if sparse { stride } else { 0 }),
        }
    }

    pub(super) fn bytes(&self) -> usize {
        (self.data.capacity()
            + self.scratch.capacity()
            + self.strips.iter().map(|r| r.len()).sum::<usize>())
            * 2
            + self.strips.capacity() * mem::size_of::<Box<[i16]>>()
    }

    fn pack<'a>(source: &'a [i16], dest: &'a mut Vec<i16>) -> &'a [i16] {
        dest.clear();
        for chunk in source.chunks_exact(16) {
            if dest.len() + 17 > source.len() {
                return source;
            }
            let slot = dest.len();
            dest.push(0);
            if chunk == [0; 16] {
                continue;
            }
            let mut bits = 0u16;
            for (idx, &v) in chunk.iter().enumerate() {
                if v != 0 {
                    bits |= 1u16 << idx;
                    dest.push(v);
                }
            }
            dest[slot] = bits as i16;
        }
        if dest.len() >= source.len() {
            source
        } else {
            dest
        }
    }

    fn expand(source: &[i16], dst: &mut [i16]) {
        if source.len() == dst.len() {
            dst.copy_from_slice(source);
            return;
        }
        dst.fill(0);
        if source.is_empty() {
            return;
        }
        // Only our own pack() can supply archived words. No compressed
        // JPEG bytes are used as indices, lengths or presence masks here.
        let mut at = 0;
        for chunk in dst.chunks_exact_mut(16) {
            let mut mask = source[at] as u16;
            at += 1;
            while mask != 0 {
                chunk[mask.trailing_zeros() as usize] = source[at];
                at += 1;
                mask &= mask - 1;
            }
        }
        debug_assert_eq!(at, source.len());
    }

    #[cold]
    fn exchange(&mut self, target: usize) {
        // Restore the target only after archiving the previous strip.
        // Taking ownership ensures the resident strip is never duplicated.
        let encoded = mem::take(&mut self.strips[target]);
        if let Some(previous) = self.resident {
            self.strips[previous] = Self::pack(&self.data, &mut self.scratch).into();
        }
        Self::expand(&encoded, &mut self.data);
        self.resident = Some(target);
    }

    #[inline]
    pub(super) fn block(&mut self, offset: usize) -> &mut [i16] {
        if self.strips.is_empty() {
            return &mut self.data[offset..offset + 64];
        }
        let stride = self.data.len();
        let mut local = self
            .resident
            .map_or(usize::MAX, |y| offset.wrapping_sub(y * stride));
        if local >= stride {
            let strip = offset / stride;
            self.exchange(strip);
            local = offset - strip * stride;
        }
        &mut self.data[local..local + 64]
    }

    pub(super) fn row(&self, index: usize, width: usize) -> Vec<i16> {
        if self.strips.is_empty() {
            return self.data[index * width..(index + 1) * width].to_vec();
        }
        debug_assert_eq!(self.data.len(), width);
        if self.resident == Some(index) {
            return self.data.clone();
        }
        let mut dst = vec![0; width];
        Self::expand(&self.strips[index], &mut dst);
        dst
    }
}

#[cfg(test)]
mod tests {
    use super::Plane;

    #[test]
    fn exact_for_extremes_dense_sparse_and_flat() {
        let mut buf = Vec::with_capacity(1024);
        let mut decoded = vec![0; 1024];
        for step in 1..=65 {
            let mut original = vec![0i16; 1024];
            for i in (0..1024).step_by(step) {
                original[i] = [i16::MIN, -1, 1, i16::MAX][i % 4];
            }
            let words = Plane::pack(&original, &mut buf);
            assert!(words.len() <= original.len());
            Plane::expand(words, &mut decoded);
            assert_eq!(original, decoded);
        }
        Plane::expand(&[], &mut decoded);
        assert!(decoded.iter().all(|&x| x == 0));
    }

    #[test]
    fn strip_swaps_preserve_all_previous_refinements() {
        let stride = 1024;
        let mut compact = Plane::new(stride * 160, stride, true);
        let mut full = Plane::new(stride * 160, stride, false);
        for pass in 0..6 {
            for y in (0..160).map(|i| i * 73 % 160) {
                for off in (0..stride).step_by(64) {
                    let k = (off / 64 + y * 7 + pass) % 64;
                    for p in [&mut compact, &mut full] {
                        p.block(y * stride + off)[k] = (pass as i16 - 4) * 911;
                    }
                }
            }
            for y in 0..160 {
                assert_eq!(compact.row(y, stride), full.row(y, stride));
            }
        }
        assert!(compact.bytes() < full.bytes() / 3);
    }

    #[test]
    fn skip_tiny_or_extremely_wide_components() {
        for (size, stride) in [(4096, 256), (131072, 65536), (131072, 0)] {
            let p = Plane::new(size, stride, true);
            assert!(p.strips.is_empty());
            assert_eq!(p.data.len(), size);
        }
    }
}
