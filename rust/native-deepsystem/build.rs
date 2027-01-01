fn main() {
    let path = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={path}");
    let paths = std::fs::read_to_string(path).unwrap();
    let mcp = paths
        .lines()
        .find_map(|s| s.split_once(" kMcpBinary = "))
        .unwrap()
        .1;
    println!("cargo:rustc-env=FINN_MCP={}", mcp.trim_matches(['"', ';']));
}
