use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let database = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("verbs/database");
    println!("cargo:rerun-if-changed={}", database.display());

    let mut files = fs::read_dir(database)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.sort();

    let mut code = String::from("const VERBS: &[(&str, &str)] = &[\n");
    for path in files {
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
            && path.is_file()
        {
            let filename = path.file_name().unwrap().to_str().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "verb filename must be UTF-8")
            })?;
            code.push_str(&format!("    ({filename:?}, include_str!({path:?})),\n"));
        }
    }
    code.push_str("];\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("verb_data.rs"),
        code,
    )
}
