// Wallpaper Engine .tex decoding (TEXV0005 / TEXI0001 / TEXB000x).

pub enum TexData {
    Encoded(Vec<u8>, &'static str),
    Rgba(Vec<u8>),
}

pub struct Tex {
    pub data: TexData,
    pub width: u32,
    pub height: u32,
}

struct Reader<'a> {
    b: &'a [u8],
    o: usize,
}

impl<'a> Reader<'a> {
    fn tag(&mut self) -> Result<String, String> {
        let end = self.b[self.o..]
            .iter()
            .position(|&c| c == 0)
            .ok_or("bad tag")?;
        let s = String::from_utf8_lossy(&self.b[self.o..self.o + end]).into_owned();
        self.o += end + 1;
        Ok(s)
    }

    fn i32(&mut self) -> Result<i32, String> {
        let s = self.bytes(4)?;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.o + n > self.b.len() {
            return Err("truncated texture".into());
        }
        let s = &self.b[self.o..self.o + n];
        self.o += n;
        Ok(s)
    }
}

pub fn decode(b: &[u8]) -> Result<Tex, String> {
    let mut r = Reader { b, o: 0 };
    if !r.tag()?.starts_with("TEXV") || !r.tag()?.starts_with("TEXI") {
        return Err("not a texture".into());
    }
    let format = r.i32()?;
    let flags = r.i32()?;
    let _tex_w = r.i32()?;
    let _tex_h = r.i32()?;
    let img_w = r.i32()?.max(1) as usize;
    let img_h = r.i32()?.max(1) as usize;
    let _unknown = r.i32()?;
    if flags & 4 != 0 {
        return Err("animated sprite sheet".into());
    }

    let container = r.tag()?;
    let version: u32 = container
        .strip_prefix("TEXB")
        .and_then(|v| v.parse().ok())
        .ok_or("unknown container")?;
    let _image_count = r.i32()?;
    let mut free_image_format = -1;
    if version >= 3 {
        free_image_format = r.i32()?;
    }
    if version >= 4 && r.i32()? != 0 {
        return Err("video texture".into());
    }

    if r.i32()? < 1 {
        return Err("no mipmaps".into());
    }
    let mip_w = r.i32()?.max(1) as usize;
    let mip_h = r.i32()?.max(1) as usize;
    let data = if version >= 2 {
        let compressed = r.i32()?;
        let decompressed_size = r.i32()?.max(0) as usize;
        let size = r.i32()?.max(0) as usize;
        let raw = r.bytes(size)?;
        if compressed == 1 {
            lz4_flex::block::decompress(raw, decompressed_size).map_err(|e| e.to_string())?
        } else {
            raw.to_vec()
        }
    } else {
        let size = r.i32()?.max(0) as usize;
        r.bytes(size)?.to_vec()
    };

    if free_image_format != -1 {
        let ext = if data.starts_with(b"\x89PNG") {
            "png"
        } else if data.starts_with(&[0xFF, 0xD8]) {
            "jpg"
        } else if data.starts_with(b"GIF8") {
            "gif"
        } else if data.starts_with(b"BM") {
            "bmp"
        } else {
            return Err("unsupported embedded image".into());
        };
        return Ok(Tex {
            data: TexData::Encoded(data, ext),
            width: img_w as u32,
            height: img_h as u32,
        });
    }

    let rgba = match format {
        0 => data,
        4 => decode_bc(&data, mip_w, mip_h, 3),
        6 => decode_bc(&data, mip_w, mip_h, 2),
        7 => decode_bc(&data, mip_w, mip_h, 1),
        8 => data.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        9 => data.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        _ => return Err(format!("unsupported texture format {format}")),
    };
    if rgba.len() < mip_w * mip_h * 4 {
        return Err("texture data too short".into());
    }

    let w = img_w.min(mip_w);
    let h = img_h.min(mip_h);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = y * mip_w * 4;
        out.extend_from_slice(&rgba[row..row + w * 4]);
    }
    Ok(Tex {
        data: TexData::Rgba(out),
        width: w as u32,
        height: h as u32,
    })
}

fn rgb565(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u32;
    let g = ((c >> 5) & 63) as u32;
    let b = (c & 31) as u32;
    [
        ((r * 255 + 15) / 31) as u8,
        ((g * 255 + 31) / 63) as u8,
        ((b * 255 + 15) / 31) as u8,
    ]
}

fn mix(a: [u8; 3], b: [u8; 3], wa: u32, wb: u32) -> [u8; 4] {
    let f = |i: usize| ((a[i] as u32 * wa + b[i] as u32 * wb) / (wa + wb)) as u8;
    [f(0), f(1), f(2), 255]
}

/// kind: 1 = BC1/DXT1, 2 = BC2/DXT3, 3 = BC3/DXT5
fn decode_bc(data: &[u8], w: usize, h: usize, kind: u8) -> Vec<u8> {
    let bw = w.div_ceil(4);
    let bh = h.div_ceil(4);
    let block_size = if kind == 1 { 8 } else { 16 };
    let mut out = vec![0u8; w * h * 4];

    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * block_size;
            if off + block_size > data.len() {
                continue;
            }
            let blk = &data[off..off + block_size];

            let mut alpha = [255u8; 16];
            if kind == 2 {
                for (i, a) in alpha.iter_mut().enumerate() {
                    let byte = blk[i / 2];
                    *a = if i % 2 == 0 { byte & 15 } else { byte >> 4 } * 17;
                }
            } else if kind == 3 {
                let a0 = blk[0] as u32;
                let a1 = blk[1] as u32;
                let mut bits: u64 = 0;
                for i in 0..6 {
                    bits |= (blk[2 + i] as u64) << (8 * i);
                }
                let mut pal = [0u32; 8];
                pal[0] = a0;
                pal[1] = a1;
                if a0 > a1 {
                    for i in 1..7 {
                        pal[i + 1] = ((7 - i as u32) * a0 + i as u32 * a1) / 7;
                    }
                } else {
                    for i in 1..5 {
                        pal[i + 1] = ((5 - i as u32) * a0 + i as u32 * a1) / 5;
                    }
                    pal[7] = 255;
                }
                for (i, a) in alpha.iter_mut().enumerate() {
                    *a = pal[((bits >> (3 * i)) & 7) as usize] as u8;
                }
            }

            let cb = if kind == 1 { blk } else { &blk[8..] };
            let c0 = u16::from_le_bytes([cb[0], cb[1]]);
            let c1 = u16::from_le_bytes([cb[2], cb[3]]);
            let idx = u32::from_le_bytes([cb[4], cb[5], cb[6], cb[7]]);
            let p0 = rgb565(c0);
            let p1 = rgb565(c1);
            let mut pal = [[p0[0], p0[1], p0[2], 255], [p1[0], p1[1], p1[2], 255], [0; 4], [0; 4]];
            if kind != 1 || c0 > c1 {
                pal[2] = mix(p0, p1, 2, 1);
                pal[3] = mix(p0, p1, 1, 2);
            } else {
                pal[2] = mix(p0, p1, 1, 1);
            }

            for i in 0..16 {
                let px = bx * 4 + i % 4;
                let py = by * 4 + i / 4;
                if px >= w || py >= h {
                    continue;
                }
                let c = pal[((idx >> (2 * i)) & 3) as usize];
                let o = (py * w + px) * 4;
                out[o..o + 3].copy_from_slice(&c[..3]);
                out[o + 3] = if kind == 1 { c[3] } else { alpha[i] };
            }
        }
    }
    out
}
