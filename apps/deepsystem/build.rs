fn main() {
    let path = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={path}");
    let header = std::fs::read_to_string(path).unwrap();
    let mcp = header
        .lines()
        .find_map(|line| line.split_once(" kMcpBinary = \""))
        .unwrap()
        .1
        .strip_suffix("\";")
        .unwrap();
    println!("cargo:rustc-env=FINN_MCP={mcp}");
}
