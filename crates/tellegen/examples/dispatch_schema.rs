//! Serialized experimental distribution OPF results for browser consumers.
fn main() {
    let schema = tellegen::distribution_opf::schema();
    println!(
        "{}",
        serde_json::to_string_pretty(&schema).expect("distribution OPF schema")
    );
}
