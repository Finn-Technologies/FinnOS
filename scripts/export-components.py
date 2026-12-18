"""Export a component from the FinnOS checkout into a fresh directory."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess

os.chdir(Path(__file__).resolve().parents[1])
sources = {
    "FinnOS-SDK": "rust/ui rust/session ui/_tokens.fui src/common/paths.hpp assets/apps.registry assets/icons/apps assets/icons/shell/info.svg assets/icons/LICENSE-hugeicons.md",
    "Finn-System-UI": "rust/desktop rust/settings rust/preview-registry.py VERSION assets/apps.registry src/shell rust/ui/icons",
    "Finn-Hardware": """base/apple-silicon base/finn-apple* base/finn-macbook* base/packages.apple-silicon
        base/pkgbuilds/apple-t2-audio-config tools/finn-apple* tools/finn-macbook* tools/finn-t2*
        tools/finn-j713* tools/finn-touch-id* tools/finn-guest-tools src/system/apple_silicon_profile.hpp
        src/system/macbook_profile.hpp src/system/guest_tools.* docs/apple* docs/hardware.md
        docs/macbook-support.md tests/unit/test_apple_silicon_profile.cpp tests/unit/test_macbook_profile.cpp""",
}
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("component", choices=sources)
parser.add_argument("destination", type=Path)
parser.add_argument("--sdk-rev")
args = parser.parse_args()
name, out = args.component, args.destination
if name == "Finn-System-UI" and not re.fullmatch("[0-9a-f]{40}", args.sdk_rev or ""):
    parser.error("System UI requires --sdk-rev with the complete FinnOS SDK commit hash")
out.mkdir(parents=True)
files = subprocess.check_output(["git", "ls-files", "-z", "--", "LICENSE", "NOTICE", "CREDITS",
                                 *sources[name].split()]).decode().split("\0")
for file in filter(None, files):
    (out / file).parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(file, out / file)
shutil.copy2(f"scripts/components/{name}.md", out / "README.md")
(out / ".gitignore").write_text("/target/\n")
if name == "Finn-Hardware":
    shutil.copy2("scripts/components/hardware.mk", out / "Makefile")
else:
    members = ["rust/ui", "rust/session"]
    if name == "Finn-System-UI":
        members = ["rust/desktop", "rust/settings"]
        for member in members:
            manifest = out / member / "Cargo.toml"
            dep = '{ git = "https://github.com/Finn-Technologies/FinnOS-SDK", rev = "' + args.sdk_rev + '" }'
            manifest.write_text(re.sub(r"^(finn-ui|finn-session-client)\s*=.*$",
                                       lambda m: m[1] + " = " + dep, manifest.read_text(), flags=re.M))
    profile = Path("rust/Cargo.toml").read_text().split("[profile.release]")[1]
    (out / "Cargo.toml").write_text(f'[workspace]\nresolver = "2"\nmembers = {members}\n\n[profile.release]' + profile)
    shutil.copy2("rust/Cargo.lock", out / "Cargo.lock")
    subprocess.run(["cargo", "check", "--workspace"], cwd=out,
                   stdout=subprocess.DEVNULL, check=True)
