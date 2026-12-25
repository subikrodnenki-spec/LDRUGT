//! Установка ускорения для NVIDIA. Папку `models`, куда его поставить,
//! указывает переменная `UGT_INSTALL_BOOSTER`, а без неё тест пропускается:
//! скачивать пришлось бы больше шестисот мегабайтов.

use std::path::PathBuf;

use ugt_core::CancelToken;
use ugt_model_runtime::{BOOSTER, ModelPackage};

#[test]
fn booster_is_installed_and_passes_the_check() {
    let Some(models) = std::env::var_os("UGT_INSTALL_BOOSTER").map(PathBuf::from) else {
        eprintln!("ПРОПУЩЕНО: не указано, куда ставить ускорение");
        return;
    };
    let mut done = 0;
    BOOSTER
        .install(&models, &CancelToken::default(), &mut |count| done += count)
        .expect("ускорение ставится");
    assert_eq!(done, BOOSTER.size_bytes());
    let package = ModelPackage::find(&[models], BOOSTER.name).expect("ускорение на месте");
    package.verify().expect("файлы целы");
    println!(
        "{} файлов, {} байтов",
        package.manifest.files.len(),
        package.size_bytes()
    );
}
