use serde_json::Value;
use std::{fmt::Write, fs, path::Path};

fn read(path: &str) -> Value {
    println!("cargo:rerun-if-changed={path}");
    serde_json::from_slice(&fs::read(path).unwrap_or_else(|error| panic!("{path}: {error}")))
        .unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn emit_value(output: &mut String, value: &Value) {
    match value {
        Value::Null => output.push_str("Value::Null"),
        Value::Bool(value) => write!(output, "Value::Bool({value})").unwrap(),
        Value::String(value) => write!(output, "Value::String({value:?}.into())").unwrap(),
        Value::Number(value) => {
            if let Some(value) = value.as_u64() {
                write!(output, "Value::from({value}u64)").unwrap();
            } else if let Some(value) = value.as_i64() {
                write!(output, "Value::from({value}i64)").unwrap();
            } else {
                let bits = value.as_f64().unwrap().to_bits();
                write!(output, "Value::from(f64::from_bits({bits}u64))").unwrap();
            }
        }
        Value::Array(values) => {
            output.push_str("Value::Array(vec![");
            for value in values {
                emit_value(output, value);
                output.push(',');
            }
            output.push_str("])");
        }
        Value::Object(values) => {
            output.push_str("Value::Object([");
            for (key, value) in values {
                write!(output, "({key:?}.into(),").unwrap();
                emit_value(output, value);
                output.push_str("),");
            }
            output.push_str("].into_iter().collect())");
        }
    }
}

pub fn compile(output_dir: &Path) {
    let mut output = String::from("use serde_json::Value;\n");
    for (name, path, full_only) in [
        ("default_settings", "assets/paper/default-settings.json", false),
        ("music_colors", "assets/paper/music-colors.json", true),
    ] {
        if full_only {
            output.push_str("#[cfg(feature = \"full\")]\n");
        }
        writeln!(output, "pub(crate) fn {name}() -> Value {{").unwrap();
        emit_value(&mut output, &read(path));
        output.push_str("\n}\n");
    }
    output.push_str("#[cfg(feature = \"full\")]\n");
    output
        .push_str("pub(crate) const FRAMEWORK_FINGERPRINTS: &[(usize, u64, &[u8], usize)] = &[\n");
    let fingerprints = read("assets/pointer/framework-fingerprints.json");
    for fingerprint in fingerprints.as_array().unwrap() {
        let kind = fingerprint["kind"].as_u64().unwrap();
        let axis = fingerprint["axis"].as_u64().unwrap();
        let hash = fingerprint["hash"].as_u64().unwrap();
        assert!(kind < 33 && axis < 33);
        let bytes: Vec<_> = fingerprint["signature"]
            .as_array()
            .unwrap()
            .iter()
            .map(|byte| u8::try_from(byte.as_u64().unwrap()).unwrap())
            .collect();
        assert_eq!(bytes.len(), 24 * 24);
        writeln!(output, "({kind}, {hash}, &{bytes:?}, {axis}),").unwrap();
    }
    output.push_str("];\n");

    let kit = read("assets/paper/kit.json");
    output.push_str("#[cfg(feature = \"full\")]\n");
    output.push_str(
        "pub(crate) fn widget_icon(name: &str) -> Option<(f32, &'static [IconPath])> {\nmatch name {\n",
    );
    for name in [
        "disc",
        "icon.prev",
        "icon.pause",
        "icon.play",
        "icon.next",
        "icon.open",
        "icon.pin",
        "icon.pinOff",
        "icon.grip",
        "slot.small",
        "slot.mid",
        "slot.big",
    ] {
        let shape = &kit["shapes"][name];
        let width = shape["width"].as_f64().unwrap_or(24.0) as f32;
        writeln!(output, "{name:?} => Some(({width:?}, &[").unwrap();
        for path in shape["paths"]
            .as_array()
            .unwrap_or_else(|| panic!("missing {name}"))
        {
            let data: Vec<_> = path["d"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_f64)
                .map(|v| v as f32)
                .collect();
            let opacity = path["alpha"].as_f64().unwrap_or(1.0) as f32;
            let stroke = (!path["fill"].as_bool().unwrap_or(false))
                .then(|| path["width"].as_f64().unwrap_or(1.5) as f32);
            writeln!(
                output,
                "IconPath {{ data: &{data:?}, opacity: {opacity:?}, stroke: {stroke:?} }},"
            )
            .unwrap();
        }
        output.push_str("])),\n");
    }
    output.push_str("_ => None,\n}\n}\n");
    fs::write(output_dir.join("bundled_assets.rs"), output).expect("write generated assets");
}
