//! Собирает маленькие бандлы для тестов: файлы настоящих игр в проект класть
//! нельзя, а без Unity их больше взять негде.

use super::StringTable;

const TYPE_STRING: u32 = 0x8000_0000 + 840;
const NAME_M_NAME: u32 = 0x8000_0000 + 427;
const ALIGN: i32 = 0x4000;

/// Бандл с таблицами, устроенный так же, как у Unity 6.
#[must_use]
pub fn bundle(tables: &[StringTable], compressed: bool) -> Vec<u8> {
    let file = serialized(tables);
    let pack = |bytes: &[u8]| {
        if compressed {
            lz4_flex::block::compress(bytes)
        } else {
            bytes.to_vec()
        }
    };
    let compression = if compressed { 3 } else { 0 };
    let packed = pack(&file);

    let mut info = vec![0; 16];
    info.extend(1_u32.to_be_bytes());
    info.extend(size(file.len()).to_be_bytes());
    info.extend(size(packed.len()).to_be_bytes());
    info.extend(u16::to_be_bytes(compression));
    info.extend(1_u32.to_be_bytes());
    info.extend(0_u64.to_be_bytes());
    info.extend(u64::from(size(file.len())).to_be_bytes());
    info.extend(4_u32.to_be_bytes());
    info.extend(b"CAB-sample\0");
    let packed_info = pack(&info);

    let mut bytes = b"UnityFS\0\0\0\0\x085.x.x\x006000.2.7f2\0".to_vec();
    let total_place = bytes.len();
    bytes.extend([0; 8]);
    bytes.extend(size(packed_info.len()).to_be_bytes());
    bytes.extend(size(info.len()).to_be_bytes());
    bytes.extend((0x40 | u32::from(compression)).to_be_bytes());
    align(&mut bytes, 16);
    bytes.extend(packed_info);
    bytes.extend(packed);
    let total = u64::from(size(bytes.len()));
    bytes[total_place..total_place + 8].copy_from_slice(&total.to_be_bytes());
    bytes
}

/// Объект сцены: класс его скрипта и строки, которые в нём записаны.
pub type Behaviour<'a> = (&'a str, &'a [&'a str]);

/// Файл сцены без описания полей, как в готовых играх. Скрипты лежат в нём же.
#[must_use]
pub fn scene(behaviours: &[Behaviour<'_>]) -> Vec<u8> {
    let mut objects = Vec::new();
    for (number, (class, texts)) in behaviours.iter().enumerate() {
        let script = number as i64 + 1000;
        let mut content = Vec::new();
        text(&mut content, class);
        content.extend([0; 20]);
        text(&mut content, class);
        objects.push((script, 1, content));
        let mut content = vec![0; 20];
        content.extend(script.to_le_bytes());
        text(&mut content, "");
        // Цвет и другие числа перед текстом.
        content.extend([0, 0, 128, 63].repeat(4));
        for line in *texts {
            text(&mut content, line);
        }
        objects.push((number as i64 + 1, 0, content));
    }
    without_fields(&objects)
}

/// Таблица языков плагина `I2 Localization`.
#[must_use]
pub fn language_table(languages: &[(&str, &str)], terms: &[(&str, &[&str])]) -> Vec<u8> {
    let mut content = vec![0; 28];
    text(&mut content, "I2Languages");
    content.extend([0; 12]);
    content.extend(size(terms.len()).to_le_bytes());
    for (name, texts) in terms {
        text(&mut content, name);
        content.extend([0; 4]);
        content.extend(size(texts.len()).to_le_bytes());
        for line in *texts {
            text(&mut content, line);
        }
        content.extend(size(texts.len()).to_le_bytes());
        content.resize(content.len() + texts.len(), 0);
        align(&mut content, 4);
        content.extend([0; 4]);
    }
    content.extend([0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]);
    content.extend(size(languages.len()).to_le_bytes());
    for (name, code) in languages {
        text(&mut content, name);
        text(&mut content, code);
        content.extend([0; 4]);
    }
    without_fields(&[(1, 0, content)])
}

/// Реплики плагина `Adventure Creator`: текст автора и переводы.
#[must_use]
pub fn speech(lines: &[(&str, &[&str])]) -> Vec<u8> {
    let mut content = vec![0; 28];
    text(&mut content, "SpeechManager");
    content.extend([0, 0, 128, 63].repeat(4));
    // Папка озвучки: эта настройка по записи похожа на реплику.
    text(&mut content, "Speech");
    text(&mut content, "");
    content.extend([0; 4]);
    content.extend(size(1).to_le_bytes());
    text(&mut content, "");
    content.extend(size(lines.len()).to_le_bytes());
    for (number, (original, translations)) in lines.iter().enumerate() {
        content.extend([0; 4]);
        content.extend(size(number).to_le_bytes());
        // Сцена, кто говорит, сама реплика и откуда она.
        text(&mut content, "");
        text(&mut content, "Narrator");
        text(&mut content, original);
        text(&mut content, "From: Cutscene");
        content.extend([0; 4]);
        content.extend(size(translations.len()).to_le_bytes());
        for line in *translations {
            text(&mut content, line);
        }
        content.extend([0; 40]);
    }
    without_fields(&[(1, 0, content)])
}

/// Номер объекта, номер типа (0: `MonoBehaviour`, 1: `MonoScript`), содержимое.
fn without_fields(objects: &[(i64, u32, Vec<u8>)]) -> Vec<u8> {
    let mut bytes = vec![0; 48];
    bytes.extend(b"2022.3.62f3\0");
    bytes.extend(19_i32.to_le_bytes());
    bytes.push(0);
    bytes.extend(2_u32.to_le_bytes());
    for class in [114_i32, 115] {
        bytes.extend(class.to_le_bytes());
        bytes.extend([0; 3]);
        bytes.resize(bytes.len() + if class == 114 { 32 } else { 16 }, 0);
    }
    bytes.extend(size(objects.len()).to_le_bytes());
    let mut data = Vec::new();
    for (id, kind, content) in objects {
        align(&mut data, 16);
        align(&mut bytes, 4);
        bytes.extend(id.to_le_bytes());
        bytes.extend(u64::from(size(data.len())).to_le_bytes());
        bytes.extend(size(content.len()).to_le_bytes());
        bytes.extend(kind.to_le_bytes());
        data.extend(content);
    }
    // Ни ссылок на скрипты, ни других файлов.
    bytes.extend([0; 8]);
    let metadata = size(bytes.len() - 48);
    align(&mut bytes, 16);
    let data_start = u64::from(size(bytes.len()));
    bytes.extend(data);
    let total = u64::from(size(bytes.len()));
    bytes[8..12].copy_from_slice(&22_u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&metadata.to_be_bytes());
    bytes[24..32].copy_from_slice(&total.to_be_bytes());
    bytes[32..40].copy_from_slice(&data_start.to_be_bytes());
    bytes
}

/// Поля таблицы: уровень, массив ли это, тип, имя, размер, выравнивание.
const FIELDS: [(u8, bool, &str, &str, i32, i32); 19] = [
    (0, false, "MonoBehaviour", "Base", -1, 0),
    (1, false, "UInt8", "m_Enabled", 1, ALIGN),
    (1, false, "string", "m_Name", -1, 0),
    (2, true, "Array", "Array", -1, ALIGN),
    (3, false, "int", "size", 4, 0),
    (3, false, "char", "data", 1, 0),
    (1, false, "LocaleIdentifier", "m_LocaleId", -1, 0),
    (2, false, "string", "m_Code", -1, 0),
    (3, true, "Array", "Array", -1, ALIGN),
    (4, false, "int", "size", 4, 0),
    (4, false, "char", "data", 1, 0),
    (1, false, "TableEntryData", "m_TableData", -1, 0),
    (2, true, "Array", "Array", -1, 0),
    (3, false, "int", "size", 4, 0),
    (3, false, "TableEntryData", "data", -1, 0),
    (4, false, "SInt64", "m_Id", 8, 0),
    (4, false, "string", "m_Localized", -1, 0),
    (5, true, "Array", "Array", -1, ALIGN),
    (1, false, "ManagedReferencesRegistry", "references", -1, 0),
];

fn serialized(tables: &[StringTable]) -> Vec<u8> {
    let mut nodes = Vec::new();
    let mut names = Vec::new();
    for (level, is_array, kind, name, size, meta) in FIELDS {
        nodes.extend(1_u16.to_le_bytes());
        nodes.extend([level, u8::from(is_array)]);
        nodes.extend(name_offset(&mut names, kind).to_le_bytes());
        nodes.extend(name_offset(&mut names, name).to_le_bytes());
        nodes.extend(size.to_le_bytes());
        nodes.extend(0_i32.to_le_bytes());
        nodes.extend(meta.to_le_bytes());
        nodes.extend(0_i64.to_le_bytes());
    }

    let mut data = Vec::new();
    let mut objects = Vec::new();
    for (number, table) in tables.iter().enumerate() {
        align(&mut data, 16);
        let start = data.len();
        data.extend([1, 0, 0, 0]);
        text(&mut data, &format!("{}_{}", table.name, table.locale));
        text(&mut data, &table.locale);
        data.extend(size(table.rows.len()).to_le_bytes());
        for row in &table.rows {
            data.extend(row.id.to_le_bytes());
            text(&mut data, &row.text);
        }
        objects.push((number as i64 + 1, start, data.len() - start));
    }

    let mut bytes = vec![0; 48];
    bytes.extend(b"6000.2.7f2\0");
    bytes.extend(19_i32.to_le_bytes());
    bytes.push(1);
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend(114_i32.to_le_bytes());
    bytes.push(0);
    bytes.extend(0_u16.to_le_bytes());
    bytes.extend([0; 32]);
    bytes.extend(size(FIELDS.len()).to_le_bytes());
    bytes.extend(size(names.len()).to_le_bytes());
    bytes.extend(nodes);
    bytes.extend(names);
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend(size(objects.len()).to_le_bytes());
    for (id, start, length) in objects {
        align(&mut bytes, 4);
        bytes.extend(id.to_le_bytes());
        bytes.extend(u64::from(size(start)).to_le_bytes());
        bytes.extend(size(length).to_le_bytes());
        bytes.extend(0_u32.to_le_bytes());
    }
    align(&mut bytes, 16);
    let data_start = u64::from(size(bytes.len()));
    bytes.extend(data);

    let total = u64::from(size(bytes.len()));
    bytes[8..12].copy_from_slice(&22_u32.to_be_bytes());
    bytes[24..32].copy_from_slice(&total.to_be_bytes());
    bytes[32..40].copy_from_slice(&data_start.to_be_bytes());
    bytes
}

fn name_offset(names: &mut Vec<u8>, name: &str) -> u32 {
    match name {
        "string" => TYPE_STRING,
        "m_Name" => NAME_M_NAME,
        _ => {
            let offset = size(names.len());
            names.extend(name.as_bytes());
            names.push(0);
            offset
        }
    }
}

fn text(data: &mut Vec<u8>, text: &str) {
    data.extend(size(text.len()).to_le_bytes());
    data.extend(text.as_bytes());
    align(data, 4);
}

fn align(bytes: &mut Vec<u8>, step: usize) {
    bytes.resize(bytes.len().next_multiple_of(step), 0);
}

fn size(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}
