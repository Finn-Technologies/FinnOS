fn main() {
    let path = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={path}");
    let header = std::fs::read_to_string(path).unwrap();
    for key in [
        "kSessionDirectory",
        "kSessionSocket",
        "kCataloguePath",
        "kInstalledPath",
        "kIconDir",
        "kCompositorStateDir",
        "kSessionLockPath",
        "kLoginMarkerPath",
        "kLogoutRequestPath",
    ] {
        let marker = format!(" {key} = ");
        let literal = header
            .lines()
            .find_map(|line| line.split_once(&marker))
            .unwrap()
            .1;
        let value = literal
            .strip_prefix('"')
            .unwrap()
            .strip_suffix("\";")
            .unwrap();
        println!("cargo:rustc-env={key}={value}");
    }
}
