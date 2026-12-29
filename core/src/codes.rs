use crate::encode::on_white;
use crate::tool::ToolError;
use image::{DynamicImage, GrayImage, ImageFormat, ImageReader, Limits, Luma};
use rxing::{BarcodeFormat, EncodeHints, MultiFormatWriter, Writer};
use std::fmt::Write;
use std::io::Cursor;

const PNG_MODULE_PIXELS: u32 = 10;
const BAR_HEIGHT_SHARE: f32 = 0.4;
const MAX_SIDE: u32 = 12_000;
const LINEAR_FORMATS: [BarcodeFormat; 6] = [
    BarcodeFormat::CODE_128,
    BarcodeFormat::CODE_39,
    BarcodeFormat::EAN_13,
    BarcodeFormat::EAN_8,
    BarcodeFormat::UPC_A,
    BarcodeFormat::ITF,
];

pub struct Code {
    pub svg: String,
    pub png: Vec<u8>,
}

pub struct FoundCode {
    pub format: String,
    pub text: String,
}

pub fn make_code(text: &str, format: &str) -> Result<Code, ToolError> {
    let format = match format {
        "QR code" => BarcodeFormat::QR_CODE,
        "Data Matrix" => BarcodeFormat::DATA_MATRIX,
        "Aztec" => BarcodeFormat::AZTEC,
        "PDF417" => BarcodeFormat::PDF_417,
        "Code 128" => BarcodeFormat::CODE_128,
        "Code 39" => BarcodeFormat::CODE_39,
        "EAN-13" => BarcodeFormat::EAN_13,
        "EAN-8" => BarcodeFormat::EAN_8,
        "UPC-A" => BarcodeFormat::UPC_A,
        "ITF" => BarcodeFormat::ITF,
        other => return Err(ToolError::Code(format!("{other} is not supported"))),
    };
    let hints = EncodeHints {
        CharacterSet: (format == BarcodeFormat::QR_CODE).then(|| "UTF-8".to_owned()),
        ..EncodeHints::default()
    };
    let matrix = MultiFormatWriter
        .encode_with_hints(text, &format, 0, 0, &hints)
        .map_err(|error| ToolError::Code(error.to_string()))?;
    let linear = LINEAR_FORMATS.contains(&format);
    let width = matrix.getWidth();
    let height = if linear {
        (width as f32 * BAR_HEIGHT_SHARE) as u32
    } else {
        matrix.getHeight()
    };
    let is_dark = |x: u32, y: u32| matrix.get(x, if linear { 0 } else { y });
    Ok(Code {
        svg: draw_svg(width, height, if linear { 1 } else { height }, &is_dark),
        png: draw_png(width, height, &is_dark)?,
    })
}

fn draw_svg(width: u32, height: u32, rows: u32, is_dark: &dyn Fn(u32, u32) -> bool) -> String {
    let row_height = height / rows;
    let mut path = String::new();
    for y in 0..rows {
        for x in (0..width).filter(|&x| is_dark(x, y)) {
            let _ = write!(path, "M{x} {}h1v{row_height}h-1z", y * row_height);
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"-4 -4 {} {}\" shape-rendering=\"crispEdges\"><path fill=\"#fff\" d=\"M-4-4h{0}v{1}h-{0}z\"/><path d=\"{path}\"/></svg>",
        width + 8,
        height + 8
    )
}

fn draw_png(
    width: u32,
    height: u32,
    is_dark: &dyn Fn(u32, u32) -> bool,
) -> Result<Vec<u8>, ToolError> {
    let quiet = 4;
    let inside = |value: u32, limit: u32| value.checked_sub(quiet).filter(|&v| v < limit);
    let picture = GrayImage::from_fn(
        (width + 2 * quiet) * PNG_MODULE_PIXELS,
        (height + 2 * quiet) * PNG_MODULE_PIXELS,
        |x, y| {
            let module = (
                inside(x / PNG_MODULE_PIXELS, width),
                inside(y / PNG_MODULE_PIXELS, height),
            );
            let dark = matches!(module, (Some(x), Some(y)) if is_dark(x, y));
            Luma([if dark { 0 } else { 255 }])
        },
    );
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

pub fn read_codes(bytes: &[u8]) -> Result<Vec<FoundCode>, ToolError> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let luma = DynamicImage::from(on_white(reader.decode()?)).into_luma8();
    let (width, height) = luma.dimensions();
    let found = rxing::helpers::detect_multiple_in_luma(luma.into_raw(), width, height);
    Ok(found
        .unwrap_or_default()
        .iter()
        .map(|code| FoundCode {
            format: code.getBarcodeFormat().to_string(),
            text: code.getText().to_owned(),
        })
        .collect())
}
