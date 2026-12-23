//! Corujinha animada do rodapé: 60 quadros de um loop de 4 s em
//! 228x270 (bem acima do tamanho exibido), embutidos em formato compacto
//! próprio (quadro base em RLE + diferença de cada quadro para o anterior;
//! o corpo fica parado, então é leve). Pixels BGRA pré-multiplicados; o quadro é
//! reduzido para o tamanho exato da tela com média de área (downscale_box)
//! e desenhado 1:1, sem o serrilhado da redução do AlphaBlend.

const DATA: &[u8] = include_bytes!("../resources/owl-anim.bin");

pub struct OwlAnim {
    data: &'static [u8],
    pub width: usize,
    pub height: usize,
    pub frames: usize,
}

impl OwlAnim {
    pub fn load() -> Option<Self> {
        Self::parse(DATA)
    }

    fn parse(data: &'static [u8]) -> Option<Self> {
        if data.len() < 12 || &data[..6] != b"NBOWL2" {
            return None;
        }
        let u16_at = |o: usize| u16::from_le_bytes([data[o], data[o + 1]]) as usize;
        let (width, height, frames) = (u16_at(6), u16_at(8), u16_at(10));
        if width == 0 || height == 0 || frames == 0 || width > 512 || height > 512 {
            return None;
        }
        let header = 12 + frames + 4 * frames;
        if data.len() < header {
            return None;
        }
        let anim = Self { data, width, height, frames };
        // Todos os offsets precisam cair dentro do arquivo.
        for f in 0..frames {
            if anim.offset(f)? >= data.len() {
                return None;
            }
        }
        Some(anim)
    }

    fn offset(&self, frame: usize) -> Option<usize> {
        let o = 12 + self.frames + 4 * frame;
        let bytes = self.data.get(o..o + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    }

    pub fn duration_ms(&self, frame: usize) -> u32 {
        self.data.get(12 + frame % self.frames).copied().unwrap_or(67) as u32
    }

    /// Desenha o quadro no buffer BGRA pré-multiplicado. O quadro 0 é a
    /// base; os demais são diferença do anterior, então precisam ser
    /// aplicados em sequência (voltar ao 0 redesenha a base).
    pub fn apply_frame(&self, frame: usize, dst: &mut [u8]) -> bool {
        if dst.len() < self.width * self.height * 4 {
            return false;
        }
        let Some(mut pos) = self.offset(frame % self.frames) else {
            return false;
        };
        let read = |pos: &mut usize, n: usize| -> Option<&'static [u8]> {
            let slice = self.data.get(*pos..*pos + n)?;
            *pos += n;
            Some(slice)
        };
        if frame % self.frames == 0 {
            let mut i = 0usize;
            while i < self.width * self.height {
                let Some(cnt) = read(&mut pos, 2) else { return false };
                let cnt = u16::from_le_bytes([cnt[0], cnt[1]]) as usize;
                let Some(px) = read(&mut pos, 4) else { return false };
                if cnt == 0 || i + cnt > self.width * self.height {
                    return false;
                }
                for _ in 0..cnt {
                    put_pixel(dst, i, px);
                    i += 1;
                }
            }
            return true;
        }
        let Some(runs) = read(&mut pos, 4) else { return false };
        let runs = u32::from_le_bytes([runs[0], runs[1], runs[2], runs[3]]) as usize;
        for _ in 0..runs {
            let Some(head) = read(&mut pos, 6) else { return false };
            let u16_at = |o: usize| u16::from_le_bytes([head[o], head[o + 1]]) as usize;
            let (y, x, len) = (u16_at(0), u16_at(2), u16_at(4));
            if y >= self.height || x + len > self.width {
                return false;
            }
            for k in 0..len {
                let Some(px) = read(&mut pos, 4) else { return false };
                put_pixel(dst, y * self.width + x + k, px);
            }
        }
        true
    }
}

/// Reduz uma imagem BGRA pré-multiplicada para o tamanho exato de destino
/// com média de área (cada pixel de destino é a média ponderada dos pixels
/// de origem que ele cobre, bordas fracionárias incluídas). É a redução
/// suave que o AlphaBlend/DrawIconEx do Windows não fazem: sem serrilhado
/// e sem borrar detalhe. Serve para a corujinha e para os ícones da lista.
pub fn downscale_box(src: &[u8], sw: usize, sh: usize, dst: &mut [u8], dw: usize, dh: usize) {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0
        || src.len() < sw * sh * 4 || dst.len() < dw * dh * 4
    {
        return;
    }
    let x_ratio = sw as f64 / dw as f64;
    let y_ratio = sh as f64 / dh as f64;
    for dy in 0..dh {
        let y0 = dy as f64 * y_ratio;
        let y1 = y0 + y_ratio;
        let sy_start = y0.floor() as usize;
        let sy_end = (y1.ceil() as usize).min(sh);
        for dx in 0..dw {
            let x0 = dx as f64 * x_ratio;
            let x1 = x0 + x_ratio;
            let sx_start = x0.floor() as usize;
            let sx_end = (x1.ceil() as usize).min(sw);
            let mut acc = [0f64; 4];
            let mut area = 0f64;
            for sy in sy_start..sy_end {
                let wy = (y1.min((sy + 1) as f64) - y0.max(sy as f64)).max(0.0);
                if wy == 0.0 {
                    continue;
                }
                for sx in sx_start..sx_end {
                    let wx = (x1.min((sx + 1) as f64) - x0.max(sx as f64)).max(0.0);
                    if wx == 0.0 {
                        continue;
                    }
                    let w = wx * wy;
                    let o = (sy * sw + sx) * 4;
                    for c in 0..4 {
                        acc[c] += src[o + c] as f64 * w;
                    }
                    area += w;
                }
            }
            let o = (dy * dw + dx) * 4;
            if area > 0.0 {
                for c in 0..4 {
                    dst[o + c] = (acc[c] / area).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

fn put_pixel(dst: &mut [u8], i: usize, bgra: &[u8]) {
    let a = bgra[3] as u32;
    dst[i * 4] = (bgra[0] as u32 * a / 255) as u8;
    dst[i * 4 + 1] = (bgra[1] as u32 * a / 255) as u8;
    dst[i * 4 + 2] = (bgra[2] as u32 * a / 255) as u8;
    dst[i * 4 + 3] = bgra[3];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coruja_embutida_decodifica_o_loop_inteiro() {
        let anim = OwlAnim::load().expect("owl-anim.bin válido");
        assert_eq!((anim.width, anim.height, anim.frames), (228, 270, 60));
        let total: u32 = (0..anim.frames).map(|f| anim.duration_ms(f)).sum();
        assert_eq!(total, 4000, "loop de 4 s");
        let mut dst = vec![0u8; anim.width * anim.height * 4];
        let mut previous = dst.clone();
        let mut changed_frames = 0;
        for f in 0..anim.frames {
            assert!(anim.apply_frame(f, &mut dst), "quadro {f}");
            if dst != previous {
                changed_frames += 1;
            }
            previous = dst.clone();
        }
        assert!(changed_frames > 30, "a coruja se mexe: {changed_frames} quadros");
        // Fundo transparente nos cantos e corpo presente no meio.
        assert_eq!(dst[3], 0);
        let center = (135 * anim.width + 114) * 4;
        assert!(dst[center + 3] > 200);
        // Voltar ao quadro 0 redesenha a base (loop fecha).
        let mut base = vec![0u8; dst.len()];
        assert!(anim.apply_frame(0, &mut base));
        assert!(anim.apply_frame(0, &mut dst));
        assert_eq!(dst, base);
    }

    #[test]
    fn reducao_por_media_de_area_suaviza() {
        // Metade preto opaco, metade branco opaco: reduzindo 4x1 para 2x1
        // cada destino fica puro; para 1x1 vira cinza médio, sem serrilha.
        let src: Vec<u8> = [0u8, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255].into();
        let mut dst = vec![0u8; 2 * 4];
        downscale_box(&src, 4, 1, &mut dst, 2, 1);
        assert_eq!(&dst[0..4], &[0, 0, 0, 255]);
        assert_eq!(&dst[4..8], &[255, 255, 255, 255]);
        let mut one = vec![0u8; 4];
        downscale_box(&src, 4, 1, &mut one, 1, 1);
        assert!((one[0] as i32 - 128).abs() <= 1 && one[3] == 255);
        // Transparente continua transparente (sem halo de cor).
        let clear = vec![0u8; 8 * 8 * 4];
        let mut small = vec![9u8; 3 * 3 * 4];
        downscale_box(&clear, 8, 8, &mut small, 3, 3);
        assert!(small.iter().all(|&b| b == 0));
    }

    #[test]
    fn arquivo_truncado_nao_quebra() {
        assert!(OwlAnim::parse(&DATA[..20]).is_none());
        assert!(OwlAnim::parse(b"lixo").is_none());
    }
}
