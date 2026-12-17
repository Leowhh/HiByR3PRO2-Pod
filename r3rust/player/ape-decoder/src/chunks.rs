// R3 Pro II extension for the vendored ape-decoder. Only one compressed
// frame is kept while a caller consumes small PCM blocks between UI events.
pub struct Blocks {
    reader: BitReader,
    remaining: usize,
    flags: i32,
    last_x: i32,
    crc: crc32fast::Hasher,
    expected: u32,
    legacy: bool,
}

impl<R: Read + Seek> ApeDecoder<R> {
    pub fn begin_blocks(&mut self, index: u32) -> ApeResult<Blocks> {
        if index >= self.total_frames() {
            return Err(ApeError::DecodingError("frame beyond end"));
        }
        let data = self.read_frame_data(index)?;
        self.begin_data(index, data)
    }
    // Read only the leading bytes for short RMS previews, on a separate
    // decoder. The output path always uses begin_blocks and checks the CRC.
    pub fn begin_preview(&mut self, index: u32) -> ApeResult<Blocks> {
        if index >= self.total_frames() {
            return Err(ApeError::DecodingError("preview beyond end"));
        }
        let offset = self.file_info.seek_byte(index) - self.seek_remainder(index) as u64;
        self.reader.seek(SeekFrom::Start(offset))?;
        let mut data = vec![0; 16384];
        let n = self.reader.read(&mut data)?;
        data.truncate(n);
        self.begin_data(index, data)
    }
    fn begin_data(&mut self, index: u32, data: Vec<u8>) -> ApeResult<Blocks> {
        let mut reader = BitReader::from_frame_bytes(&data, self.seek_remainder(index) * 8);
        drop(data);
        let header = reader.decode_value_x_bits(32);
        let flags = if header >> 31 != 0 {
            reader.decode_value_x_bits(32) as i32
        } else {
            0
        };
        let Predictors::Path16(p) = &mut self.predictors else {
            return Err(ApeError::InvalidFormat("PCM depth"));
        };
        for v in p {
            v.flush()
        }
        for v in &mut self.entropy_states {
            v.flush()
        }
        self.range_coder.flush_bit_array(&mut reader);
        Ok(Blocks {
            reader,
            remaining: self.file_info.frame_block_count(index) as usize,
            flags,
            last_x: 0,
            crc: crc32fast::Hasher::new(),
            expected: header & 0x7fff_ffff,
            legacy: self.info.version < 3990,
        })
    }
    pub fn next_blocks(
        &mut self,
        s: &mut Blocks,
        pcm: &mut Vec<u8>,
        max: usize,
    ) -> ApeResult<usize> {
        pcm.clear();
        let count = max.min(s.remaining);
        if count == 0 {
            return Ok(0);
        }
        let Predictors::Path16(p) = &mut self.predictors else {
            return Err(ApeError::InvalidFormat("PCM depth"));
        };
        let stereo = self.info.channels == 2;
        let silent = if stereo {
            s.flags & 3 == 3
        } else {
            s.flags & 1 != 0
        };
        let paired = stereo && s.flags & SPECIAL_FRAME_PSEUDO_STEREO == 0;
        let bits = self.info.bits_per_sample;
        let rc = &mut self.range_coder;
        let es = &mut self.entropy_states;
        if silent {
            pcm.resize(count * self.info.block_align as usize, 0)
        } else {
            for _ in 0..count {
                let y = if paired {
                    let ny = residual(&mut es[1], rc, &mut s.reader, s.legacy)?;
                    p[1].decompress_value(ny, s.last_x as i64)
                } else {
                    0
                };
                let nx = residual(&mut es[0], rc, &mut s.reader, s.legacy)?;
                s.last_x = p[0].decompress_value(nx, y as i64);
                let values = [s.last_x, y];
                unprepare::unprepare(
                    &values[..self.info.channels as usize],
                    self.info.channels,
                    bits,
                    pcm,
                )?;
            }
        }
        s.remaining -= count;
        s.crc.update(pcm);
        if s.remaining == 0 {
            rc.finalize(&mut s.reader);
            if s.crc.clone().finalize() >> 1 != s.expected {
                return Err(ApeError::InvalidChecksum);
            }
        }
        Ok(count)
    }
}
// Version 3.95–3.98 uses the earlier overflow CDF and a binary Rice
// remainder. Version 3.99 introduced the variable pivot model.
#[inline]
fn residual(
    r: &mut EntropyState,
    c: &mut RangeCoder,
    b: &mut BitReader,
    legacy: bool,
) -> ApeResult<i64> {
    if !legacy {
        return r.decode_value_range(c, b);
    }
    const CDF: [u32; 22] = [
        0, 14824, 28224, 39348, 47855, 53994, 58171, 60926, 62682, 63786, 64463, 64878, 65126,
        65276, 65365, 65419, 65450, 65469, 65480, 65487, 65491, 65493,
    ];
    let slot = c.range_decode_fast(b, 16);
    if slot > 65535 || c.range == 0 {
        return Err(ApeError::DecodingError("legacy symbol"));
    }
    let (symbol, start, width) = if slot >= 65493 {
        (slot - 65472, slot, 1)
    } else {
        let n = CDF.partition_point(|&x| x <= slot) - 1;
        (n as u32, CDF[n], CDF[n + 1] - CDF[n])
    };
    c.low -= c.range * start;
    c.range *= width;
    let (run, k) = if symbol == 63 {
        (0, c.range_decode_fast_with_update(b, 5)?)
    } else {
        (symbol, r.k.saturating_sub(1))
    };
    if k > 31 {
        return Err(ApeError::DecodingError("legacy rice width"));
    }
    let mut val = c.range_decode_fast_with_update(b, k.min(16))?;
    if k > 16 {
        val |= c.range_decode_fast_with_update(b, k - 16)? << 16
    }
    val = val.wrapping_add(run << k);
    r.k_sum = r
        .k_sum
        .wrapping_add(val.wrapping_add(1) / 2)
        .wrapping_sub(r.k_sum.wrapping_add(16) >> 5);
    if r.k > 0 && r.k_sum < 1 << (r.k + 4) {
        r.k -= 1
    } else if r.k < 24 && r.k_sum >= 1 << (r.k + 5) {
        r.k += 1
    }
    Ok(if val & 1 == 1 {
        1 + (val >> 1) as i64
    } else {
        -((val >> 1) as i64)
    })
}
