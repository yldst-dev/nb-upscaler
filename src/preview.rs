use anyhow::{Context, Result};
use base64::Engine;
use image::{io::Reader as ImageReader, GenericImageView, ImageOutputFormat};
use std::{io::Cursor, path::Path};

#[derive(Clone)]
pub struct LoadedPreview {
    pub data_url: String,
    pub dimensions: (u32, u32),
}

pub fn load_preview(path: &Path, max_side: u32) -> Result<LoadedPreview> {
    let image = ImageReader::open(path)
        .with_context(|| format!("이미지를 열 수 없습니다: {}", path.display()))?
        .with_guessed_format()
        .context("이미지 포맷을 인식할 수 없습니다")?
        .decode()
        .with_context(|| format!("이미지를 디코드할 수 없습니다: {}", path.display()))?;
    let dimensions = image.dimensions();
    let thumbnail = image.thumbnail(max_side, max_side);
    let mut bytes = Vec::new();
    thumbnail
        .write_to(&mut Cursor::new(&mut bytes), ImageOutputFormat::Png)
        .context("미리보기 이미지를 변환할 수 없습니다")?;
    let data_url = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    );

    Ok(LoadedPreview {
        data_url,
        dimensions,
    })
}
