//! Iconița din tray: sigla plus un punct colorat care arată starea vocii.

/// Ce arată punctul din colț.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Badge {
    /// Nu ești în voce, sau ești și taci.
    #[default]
    None,
    Speaking,
    Muted,
}

/// Desenează punctul peste o iconiță pătrată RGBA (latura `size`, în pixeli).
/// Punctul are un contur transparent, ca să se vadă pe orice fundal.
pub fn draw(base: &[u8], size: u32, badge: Badge) -> Vec<u8> {
    let mut out = base.to_vec();
    let color = match badge {
        Badge::None => return out,
        Badge::Speaking => [0x4f, 0xe0, 0x8a],
        Badge::Muted => [0xe8, 0x4a, 0x54],
    };
    let radius = size as f32 * 0.24;
    let center = size as f32 - radius;
    let gap = size as f32 * 0.07;
    for (i, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (i as u32 % size) as f32 + 0.5 - center;
        let y = (i as u32 / size) as f32 + 0.5 - center;
        let distance = (x * x + y * y).sqrt();
        // Acoperirea pixelului de către un cerc: marginile ies netede.
        let cover = |r: f32| (r - distance + 0.5).clamp(0.0, 1.0);
        let (dot, ring) = (cover(radius), cover(radius + gap));
        let alpha = pixel[3] as f32 / 255.0 * (1.0 - ring);
        for c in 0..3 {
            if dot > 0.0 {
                pixel[c] = color[c];
            }
        }
        pixel[3] = (alpha.max(dot) * 255.0).round() as u8;
    }
    // Mut: și o bară albă, ca starea să nu depindă doar de culoare.
    if badge == Badge::Muted {
        let half = (radius * 0.6, radius * 0.18);
        for (i, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i as u32 % size) as f32 + 0.5 - center;
            let y = (i as u32 / size) as f32 + 0.5 - center;
            if x.abs() <= half.0 && y.abs() <= half.1.max(0.5) {
                *pixel = [255; 4];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u32 = 32;

    fn pixel(img: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * SIZE + x) * 4) as usize;
        img[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn punctul_se_vede_doar_in_colt() {
        let base = vec![100u8; (SIZE * SIZE * 4) as usize];
        assert_eq!(draw(&base, SIZE, Badge::None), base);
        let on = draw(&base, SIZE, Badge::Speaking);
        assert_eq!(pixel(&on, 24, 24), [0x4f, 0xe0, 0x8a, 255]);
        assert_eq!(pixel(&on, 2, 2), [100; 4], "restul siglei rămâne");
        let muted = draw(&base, SIZE, Badge::Muted);
        assert_eq!(pixel(&muted, 24, 24), [255; 4], "bara");
        assert_ne!(on, muted);
    }
}
