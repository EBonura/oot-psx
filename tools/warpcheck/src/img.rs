//! RGB images: PPM/PNG in, PNG out, a 3x5 bitmap font for labels.

pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 3]>,
}

impl Img {
    pub fn new(w: usize, h: usize, c: [u8; 3]) -> Img {
        Img { w, h, px: vec![c; w * h] }
    }

    pub fn load(path: &str) -> Img {
        let b = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        if b.starts_with(b"P6") {
            // "P6\n<w> <h>\n255\n" then RGB888
            let mut fields = Vec::new();
            let mut i = 2;
            while fields.len() < 3 {
                while b[i].is_ascii_whitespace() {
                    i += 1;
                }
                let s = i;
                while !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                fields.push(std::str::from_utf8(&b[s..i]).unwrap().parse::<usize>().unwrap());
            }
            i += 1;
            let (w, h) = (fields[0], fields[1]);
            let px = b[i..i + w * h * 3].chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
            return Img { w, h, px };
        }
        let dec = png::Decoder::new(std::io::Cursor::new(b));
        let mut r = dec.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        let ch = info.color_type.samples();
        let px = buf[..info.buffer_size()].chunks(ch).map(|c| [c[0], c[ch.min(2) - 1], c[ch.min(3) - 1]]).collect();
        Img { w: info.width as usize, h: info.height as usize, px }
    }

    pub fn save(&self, path: &str) {
        let f = std::fs::File::create(path).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), self.w as u32, self.h as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut wr = e.write_header().unwrap();
        let flat: Vec<u8> = self.px.iter().flatten().copied().collect();
        wr.write_image_data(&flat).unwrap();
    }

    pub fn set(&mut self, x: i32, y: i32, c: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = c;
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, c);
            }
        }
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, th: i32, c: [u8; 3]) {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for i in 0..=n {
            let x = x0 + (x1 - x0) * i / n;
            let y = y0 + (y1 - y0) * i / n;
            self.rect(x - th / 2, y - th / 2, th, th, c);
        }
    }

    /// Paste `src` scaled by an integer factor (nearest).
    pub fn blit(&mut self, src: &Img, x: i32, y: i32, scale: usize) {
        for sy in 0..src.h * scale {
            for sx in 0..src.w * scale {
                self.set(x + sx as i32, y + sy as i32, src.px[(sy / scale) * src.w + sx / scale]);
            }
        }
    }

    /// Text in the 3x5 font (upper-cased), `s` pixels per font pixel.
    pub fn text(&mut self, x: i32, y: i32, s: i32, c: [u8; 3], txt: &str) {
        let mut cx = x;
        for ch in txt.chars() {
            let g = glyph(ch.to_ascii_uppercase());
            for (row, bits) in g.iter().enumerate() {
                for col in 0..3 {
                    if bits & (4 >> col) != 0 {
                        self.rect(cx + col * s, y + row as i32 * s, s, s, c);
                    }
                }
            }
            cx += 4 * s;
        }
    }
}

pub fn text_width(txt: &str, s: i32) -> i32 {
    txt.chars().count() as i32 * 4 * s
}

fn glyph(c: char) -> [u8; 5] {
    match c {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'Q' => [2, 5, 5, 6, 3],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '.' => [0, 0, 0, 0, 2],
        ',' => [0, 0, 0, 2, 4],
        ':' => [0, 2, 0, 2, 0],
        '%' => [5, 1, 2, 4, 5],
        '/' => [1, 1, 2, 4, 4],
        '-' => [0, 0, 7, 0, 0],
        '+' => [0, 2, 7, 2, 0],
        '=' => [0, 7, 0, 7, 0],
        '>' => [4, 2, 1, 2, 4],
        '<' => [1, 2, 4, 2, 1],
        '(' => [1, 2, 2, 2, 1],
        ')' => [4, 2, 2, 2, 4],
        '_' => [0, 0, 0, 0, 7],
        _ => [0; 5],
    }
}
