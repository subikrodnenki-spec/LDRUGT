//! Скачивает умную модель так же, как кнопка в UGT:
//! `cargo run --release -p ugt-model-runtime --example install_smart -- <папка models>`

use std::error::Error;
use std::path::PathBuf;

use ugt_core::CancelToken;
use ugt_model_runtime::{ModelPackage, SMART};

fn main() -> Result<(), Box<dyn Error>> {
    let models = PathBuf::from(std::env::args().nth(1).ok_or("укажите папку models")?);
    let (mut done, mut shown) = (0, 0);
    SMART.install(&models, &CancelToken::default(), &mut |count| {
        done += count;
        if done * 20 / SMART.size_bytes() > shown {
            shown = done * 20 / SMART.size_bytes();
            println!("{}%", shown * 5);
        }
    })?;
    let package = ModelPackage::find(&[models], SMART.name)?;
    package.verify()?;
    println!("готово: {}", package.directory.display());
    Ok(())
}
