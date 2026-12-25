//! Показывает, что лежит в бандле с таблицами строк. Файл только читается.
//!
//! `cargo run --example tables -- путь\к\файлу.bundle`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("укажите путь к бандлу")?;
    let tables = ugt_asset_extractor::unity::string_tables(&std::fs::read(path)?)?;
    for table in &tables {
        println!("{} [{}]: {}", table.name, table.locale, table.rows.len());
    }
    let total: usize = tables.iter().map(|table| table.rows.len()).sum();
    println!("всего строк: {total}");
    Ok(())
}
