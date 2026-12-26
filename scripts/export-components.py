"""Export a component or standalone app from the FinnOS checkout into a fresh directory."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

os.chdir(Path(__file__).resolve().parents[1])

SDK_URL = "https://github.com/Finn-Technologies/FinnOS-SDK"

APPS = {
    "Settings": "settings",
    "Files": "files",
    "Console": "terminal",
    "DeepSystem": "deepsystem",
    "Notes": "notes",
    "Store": "store",
    "Viewer": "viewer",
    "Monitor": "monitor",
    "Calculator": "calculator",
    "Archive": "archive",
    "Capture": "capture",
}

REVIEW = {"Settings": "rust/native-settings", "Calculator": "rust/native-calculator"}

SOURCES = {
    "FinnOS-SDK": (
        "rust/ui rust/native rust/printing rust/session rust/system rust/recovery ui/_tokens.fui src/protocol/finn-shortcuts-v1.xml "
        "assets/fonts/FixelDisplay/FixelDisplay-Regular.otf "
        "src/common/paths.hpp assets/apps.registry assets/icons/apps "
        "assets/icons/shell/info.svg assets/icons/LICENSE-hugeicons.md"
    ),
    "Finn-System-UI": (
        "rust/shell rust/desktop rust/settings rust/preview-registry.py "
        "src/common/paths.hpp VERSION assets/apps.registry assets/icons/shell "
        "src/shell rust/ui/icons"
    ),
    "Finn-Hardware": """base/apple-silicon base/finn-apple* base/finn-macbook* base/packages.apple-silicon
        base/pkgbuilds/apple-t2-audio-config tools/finn-apple* tools/finn-macbook* tools/finn-t2*
        tools/finn-j713* tools/finn-touch-id* tools/finn-guest-tools src/system/apple_silicon_profile.hpp
        src/system/macbook_profile.hpp src/system/guest_tools.* rust/system/src/hardware.rs
        docs/apple* docs/hardware.md docs/macbook-support.md
        tests/unit/test_apple_silicon_profile.cpp tests/unit/test_macbook_profile.cpp""",
    **{repo: f"rust/apps/{app_id} {REVIEW.get(repo, '')}" for repo, app_id in APPS.items()},
}

MEMBERS = {
    "FinnOS-SDK": ["rust/ui", "rust/native", "rust/printing", "rust/session", "rust/system", "rust/recovery"],
    "Finn-System-UI": ["rust/shell", "rust/desktop", "rust/settings"],
    **{repo: [f"rust/apps/{app_id}"] for repo, app_id in APPS.items()},
}

SOURCES["DeepSystem"] = (
    "src/protocol/finn-shortcuts-v1.xml "
    "apps/deepsystem assets/icons/apps/deepsystem.svg docs/deepsystem.md docs/desktop-events.md "
    "tests/deepsystem/mock-mcp.py tests/deepsystem/check_writing.py "
    "assets/icons/apps/files.svg assets/icons/apps/terminal.svg assets/icons/apps/settings-app.svg "
    "assets/icons/apps/notes.svg assets/icons/apps/calculator.svg assets/icons/shell/ds-*.svg "
    "assets/icons/shell/search-01.svg assets/icons/shell/edit-01.svg assets/icons/shell/desktop.svg "
    "assets/icons/shell/user.svg assets/icons/shell/sliders.svg assets/icons/shell/volume-02.svg "
    "assets/icons/LICENSE-hugeicons.md assets/icons/LICENSE-lucide.md"
)
MEMBERS["DeepSystem"] = ["apps/deepsystem"]

SDK_DEPS_RE = re.compile(
    r"^(finn-native|finn-printing|finn-ui|finn-session-client|finn-system|finn-recovery)\s*=.*$",
    flags=re.M,
)

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("component", choices=SOURCES)
parser.add_argument("destination", type=Path)
parser.add_argument("--sdk-rev")
parser.add_argument("--skip-check", action="store_true",
                    help="Skip cargo check / make test after exporting")
args = parser.parse_args()

name, out = args.component, args.destination
needs_sdk_rev = name == "Finn-System-UI" or name in APPS
if needs_sdk_rev and not re.fullmatch("[0-9a-f]{40}", args.sdk_rev or ""):
    parser.error(f"{name} requires --sdk-rev with the complete 40-char FinnOS-SDK commit hash")

out.mkdir(parents=True)
files = subprocess.check_output(
    ["git", "ls-files", "-z", "--", "LICENSE", "NOTICE", "CREDITS", *SOURCES[name].split()]
).decode().split("\0")
for file in filter(None, files):
    (out / file).parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(file, out / file)

readme_override = Path(f"scripts/components/{name}.md")
if readme_override.is_file():
    shutil.copy2(readme_override, out / "README.md")
elif name in APPS:
    app_readme = Path(f"rust/apps/{APPS[name]}/README.md")
    if app_readme.is_file():
        shutil.copy2(app_readme, out / "README.md")

(out / ".gitignore").write_text("/target/\n")

if name == "Finn-Hardware":
    shutil.copy2("scripts/components/hardware.mk", out / "Makefile")
    if not args.skip_check:
        subprocess.run(["make", "test"], cwd=out, check=True)
else:
    members = MEMBERS[name]
    workspaces = [out]
    if name in REVIEW:
        # Keep the native client independently buildable without the GTK workspace.
        review = out / REVIEW[name]
        workspaces.append(review)
        (review / ".gitignore").write_text("/target/\n")
        with (review / "Cargo.toml").open("a") as manifest:
            manifest.write('\n[workspace]\nresolver = "2"\n')
    if needs_sdk_rev:
        dep = f'{{ git = "{SDK_URL}", rev = "{args.sdk_rev}" }}'
        for member in members + ([REVIEW[name]] if name in REVIEW else []):
            manifest = out / member / "Cargo.toml"
            manifest.write_text(
                SDK_DEPS_RE.sub(lambda m: f"{m[1]} = {dep}", manifest.read_text())
            )
    if name == "DeepSystem":
        # Snapshot the private parser and derive the MCP constant from the
        # integration tree so the standalone client only needs Rust sources.
        app = out / "apps/deepsystem"
        parser_path = "rust/apps/calculator/src/expr.rs"
        shutil.copy2(parser_path, app / "support/expr.rs")
        main = app / "src/main.rs"
        main.write_text(main.read_text().replace("../../../" + parser_path, "../support/expr.rs"))
        header = Path("src/common/paths.hpp").read_text()
        mcp = re.search(r' kMcpBinary = "(/[A-Za-z0-9_./-]+)";', header)
        if not mcp:
            parser.error("Cannot resolve kMcpBinary from shared paths")
        (app / "build.rs").write_text(
            'fn main() {\n    println!("cargo:rustc-env=FINN_MCP=' + mcp[1] + '");\n}\n'
        )
        manifest = app / "Cargo.toml"
        deps = manifest.read_text().replace('workspace = "../../rust"\n', "")
        manifest.write_text(deps.rstrip() + "\n")
    profile = Path("rust/Cargo.toml").read_text().split("[profile.release]")[1]
    (out / "Cargo.toml").write_text(
        f'[workspace]\nresolver = "2"\nmembers = {json.dumps(members)}\n\n[profile.release]' + profile
    )
    for workspace in workspaces:
        shutil.copy2("rust/Cargo.lock", workspace / "Cargo.lock")
        if not args.skip_check:
            subprocess.run(["cargo", "check", "--workspace"], cwd=workspace, check=True)
