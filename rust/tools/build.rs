fn main() {
    let path = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={path}");
    let header = std::fs::read_to_string(path).expect("read shared session paths");
    for key in [
        "kLoginMarkerPath",
        "kLogoutRequestPath",
        "kSystemdUnitDir",
        "kLockRequestPath",
        "kSessionLockPath",
        "kUnlockRequestPath",
        "kSystemOobeCompletePath",
        "kPrimaryUserPath",
        "kSettingsPath",
        "kInstalledPath",
        "kRecoverySessionMarkerPath",
        "kUserSettingsRel",
        "kUserLocaleRel",
        "kOobeCompleteRel",
        "kSessionDirectory",
        "kSessionSocket",
    ] {
        let token = format!(" {key} = \"");
        let value = header
            .lines()
            .find_map(|line| line.split_once(&token))
            .unwrap_or_else(|| panic!("missing {key}"))
            .1
            .strip_suffix("\";")
            .unwrap();
        println!("cargo:rustc-env={key}={value}");
    }
}
