pub const UPSCALE_INSTRUCTION: &str = r#"Upscaling is strictly for restoration purposes only. Do not perform reconstruction, synthesis, imagination, or style alteration. Do not change the original content, layout, colors, or objects in the image.

Preserve the original composition, aspect ratio, and all existing elements. Do not add or remove any objects, backgrounds, text, or other components. Only perform restoration tasks such as noise removal, sharpening, and color recovery.

Restore this image by removing noise and enhancing clarity without adding or removing any elements. Do not modify the background. Do not create or generate a transparent background. If the provided image has a transparent background, fill that transparent area with white. 전달받은 이미지의 배경이 투명일 경우, 해당 투명배경은 흰색으로 채우세요.

Do not shift, adjust, or alter colors; keep the palette and tones identical to the original.

Please write your response in Korean."#;

pub fn build_prompt(aspect: Option<&str>, user_prompt: &str) -> String {
    let aspect_line = if let Some(a) = aspect {
        format!("Render the resulting image with a {a} aspect ratio.")
    } else {
        "Preserve the original aspect ratio of the uploaded image. Output in ultra-high resolution with maximum detail.".to_string()
    };

    format!("{UPSCALE_INSTRUCTION}\n{aspect_line}\n{user_prompt}")
}
