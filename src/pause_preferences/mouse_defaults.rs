use super::Snapshot;
use serde_json::Value;

// Paths and typed values measured in local Mouse & keyboard settings.
// The surrounding settings document and its headers always come from the player.
const ROOT: &str = "$0x8c1c3948";
const FIELDS: [(&str, &str, &str, u32, u32); 9] = [
    ("$0x25584db6", "$0x8f12d59c", "$0xed198e18", 10, 0),
    ("$0x25584db6", "$0x8f12d59c", "$0x1b2bda37", 10, 0),
    ("$0x25584db6", "$0x8f12d59c", "$0x4aec077e", 0, 10),
    ("$0x23683a0d", "$0xfb387d8b", "$0xa28adf98", 0, 0),
    ("$0x23683a0d", "$0x8f12d59c", "$0xdd86be4c", 7, 7),
    ("$0x23683a0d", "$0x8f12d59c", "$0x0db758b2", 7, 14),
    ("$0x23683a0d", "$0x8f12d59c", "$0x55c189fe", 7, 14),
    ("$0x23683a0d", "$0xe8c91000", "$0x9df3c1a2", 4, 0),
    ("$0x23683a0d", "$0xe8c91000", "$0x6e7eff8c", 4, 0),
];

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Scalar {
    Number(u32),
    Toggle(bool),
}

impl From<Scalar> for Value {
    fn from(value: Scalar) -> Self {
        match value {
            Scalar::Number(number) => Self::from(number),
            Scalar::Toggle(toggle) => Self::from(toggle),
        }
    }
}

use Scalar::{Number, Toggle};

const ADDITIONAL: [(&str, &str, &str, Scalar, Scalar); 12] = [
    ("$0x17d82a47", "$0x944fa9d9", "$0xd0698164", Toggle(false), Toggle(true)),
    ("$0x23683a0d", "$0xa5341017", "$0x18a3fb95", Number(1), Number(2)),
    ("$0x23683a0d", "$0xa5341017", "$0x449bfb43", Toggle(true), Toggle(false)),
    ("$0x23683a0d", "$0xa5341017", "$0x703f8c47", Toggle(true), Toggle(false)),
    ("$0x23683a0d", "$0xa5341017", "$0xf1e7bcb2", Number(4), Number(0)),
    ("$0x23683a0d", "$0xcb20b040", "$0x06af81a1", Toggle(false), Toggle(true)),
    ("$0x25584db6", "$0x8f12d59c", "$0x490691e6", Number(10), Number(8)),
    ("$0x25584db6", "$0xcb20b040", "$0x2e4a3f2c", Number(5), Number(3)),
    ("$0x25584db6", "$0xcb20b040", "$0x40db3318", Number(5), Number(3)),
    ("$0x25584db6", "$0xcb20b040", "$0xcb0db478", Number(3), Number(0)),
    ("$0x25584db6", "$0xcb20b040", "$0xe093af66", Toggle(true), Toggle(false)),
    ("$0x25584db6", "$0xcb20b040", "$0xe638e9dd", Number(5), Number(1)),
];

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tuning {
    // Field order is part of this versioned local preset format.
    tuning_v1: [u32; 9],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    additional_v2: Option<[Scalar; ADDITIONAL.len()]>,
}

impl Tuning {
    pub(super) fn mouse_default() -> Self {
        Self {
            tuning_v1: FIELDS.map(|(_, _, _, _, value)| value),
            additional_v2: Some(ADDITIONAL.map(|(_, _, _, _, value)| value)),
        }
    }

    pub(super) fn capture(source: &Snapshot) -> Option<Self> {
        let doc: Value = serde_json::from_slice(source.title_payload()?).ok()?;
        let mut values = [0; 9];
        for (index, (group, section, key, _, _)) in FIELDS.iter().copied().enumerate() {
            values[index] = u32::try_from(
                doc.get(ROOT)?
                    .get(group)?
                    .get(section)?
                    .get(key)?
                    .as_u64()?,
            )
            .ok()?;
        }
        let additional = ADDITIONAL.iter().map(|(group, section, key, _, _)| {
            let field = doc.get(ROOT)?.get(*group)?.get(*section)?.get(*key)?;
            serde_json::from_value(field.clone()).ok()
        }).collect::<Option<Vec<_>>>().and_then(|values| values.try_into().ok());
        let tuning = Self { tuning_v1: values, additional_v2: additional };
        tuning.apply(source, false)?;
        Some(tuning)
    }
}

fn hash(bytes: &[u8], mut value: u32) -> u32 {
    for &byte in bytes {
        value = value.wrapping_add_signed(i32::from(byte as i8));
        value = value.wrapping_add(value << 10);
        value ^= value >> 6;
    }
    value = value.wrapping_add(value << 3);
    value ^= value >> 11;
    value.wrapping_add(value << 15)
}

fn header_hash(header: &[u8]) -> u32 {
    [16..24, 36..292, 24..28, 28..32, 32..36, 8..12]
        .into_iter()
        .fold(0, |seed, range| hash(&header[range], seed))
}

fn data_header_hash(data: &[u8]) -> u32 {
    let mut header = [0; 368];
    header.copy_from_slice(&data[..368]);
    header[352..356].fill(0);
    hash(&header, 0x4bf672ed)
}

fn supported(data: &[u8], header: &[u8]) -> bool {
    let size = (data.len() as u32).to_le_bytes();
    data.len() > 368
        && header.len() == 296
        && data[8..12] == 2u32.to_le_bytes()
        && data[12..16] == 1u32.to_le_bytes()
        && data[16..20] == [0; 4]
        && data[24..28] == [0; 4]
        && data[360..368] == (data.len() as u64).to_le_bytes()
        && header[..4] == 6u32.to_le_bytes()
        && header[4..8] == size
        && header[16..24] == data[32..40]
        && header[28..36] == data[24..32]
        && header[36..292] == data[40..296]
        && data[352..356] == data_header_hash(data).to_le_bytes()
        && header[8..12] == hash(data, 0).to_le_bytes()
        && header[12..16] == header_hash(header).to_le_bytes()
}

// Return the original text of a direct object member. Some sections reuse
// identical key names for controls that should keep independent values.
fn member<'a>(object: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = object.trim_start().strip_prefix('{')?.trim_start();
    let mut found = None;
    while !rest.starts_with('}') {
        let mut keys = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let name = keys.next()?.ok()?;
        rest = rest[keys.byte_offset()..]
            .trim_start()
            .strip_prefix(':')?
            .trim_start();
        let mut values =
            serde_json::Deserializer::from_str(rest).into_iter::<serde::de::IgnoredAny>();
        values.next()?.ok()?;
        let (value, remaining) = rest.split_at(values.byte_offset());
        if name == key && found.replace(value).is_some() {
            return None;
        }
        rest = remaining.trim_start();
        if rest.starts_with('}') {
            break;
        }
        rest = rest.strip_prefix(',')?.trim_start();
    }
    found
}

// Keep every byte outside the chosen scalar literals, including the game's
// formatting. Reject missing, ambiguous or differently typed fields as a unit.
impl Tuning {
    pub(super) fn apply(&self, source: &Snapshot, preserve_edits: bool) -> Option<Snapshot> {
        let original = std::str::from_utf8(source.title_payload()?).ok()?;
        let data_index = source.blobs.iter().position(|b| b.starts_with(b"ASAV"))?;
        let data = &source.blobs[data_index];
        let header = &source.blobs[1 - data_index];
        if !supported(data, header) {
            return None;
        }
        let mut expected: Value = serde_json::from_str(original).ok()?;
        let mut edits = Vec::new();
        let legacy = FIELDS.into_iter().zip(self.tuning_v1)
            .map(|((g, s, k, default, _), desired)| (g, s, k, Number(default), Number(desired)));
        let additional = self.additional_v2.into_iter().flat_map(|values| {
            ADDITIONAL.into_iter().zip(values)
                .map(|((g, s, k, default, _), desired)| (g, s, k, default, desired))
        });
        for (group, section, key, default, desired) in legacy.chain(additional) {
            let field = expected
                .get_mut(ROOT)?
                .get_mut(group)?
                .get_mut(section)?
                .get_mut(key)?;
            let default = Value::from(default);
            let desired = Value::from(desired);
            if field.is_boolean() != default.is_boolean()
                || (!field.is_boolean() && field.as_u64().is_none())
                || desired.is_boolean() != default.is_boolean() {
                return None;
            }
            let literal = [ROOT, group, section, key]
                .into_iter()
                .try_fold(original, member)?;
            if literal != field.to_string() {
                return None;
            }
            if *field == desired || (preserve_edits && *field != default) {
                continue;
            }
            let start = literal.as_ptr() as usize - original.as_ptr() as usize;
            edits.push((start..start + literal.len(), desired.to_string()));
            *field = desired;
        }
        edits.sort_by_key(|(range, _)| range.start);
        let mut text = original.to_owned();
        for (range, value) in edits.into_iter().rev() {
            text.replace_range(range, &value);
        }
        if serde_json::from_str::<Value>(&text).ok()? != expected {
            return None;
        }
        let mut data = data[..368].to_vec();
        data.extend_from_slice(text.as_bytes());
        let size = u32::try_from(data.len()).ok()?;
        data[28..32].copy_from_slice(&size.to_le_bytes());
        data[360..368].copy_from_slice(&u64::from(size).to_le_bytes());
        let sum = data_header_hash(&data);
        data[352..356].copy_from_slice(&sum.to_le_bytes());
        let mut header = header.clone();
        header[4..8].copy_from_slice(&size.to_le_bytes());
        header[32..36].copy_from_slice(&size.to_le_bytes());
        header[8..12].copy_from_slice(&hash(&data, 0).to_le_bytes());
        let sum = header_hash(&header);
        header[12..16].copy_from_slice(&sum.to_le_bytes());
        let mut blobs = [data, header];
        if data_index == 1 {
            blobs.swap(0, 1);
        }
        Some(Snapshot {
            manifest: source.manifest.clone(),
            blobs,
        })
    }
}
