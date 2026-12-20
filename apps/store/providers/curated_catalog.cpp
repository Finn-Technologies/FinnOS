#include "curated_catalog.hpp"

namespace finn::store {

std::vector<StoreAppItem> build_curated_catalog() {
    std::vector<StoreAppItem> out;

    // ── Native FinnOS Apps ───────────────────────────────────────────────────
    {
        StoreAppItem a;
        a.id = "files";
        a.session_app_id = "files";
        a.name = "Files";
        a.subtitle = "Fast native file manager and package opener";
        a.description = "Browse local volumes, inspect bundles, and open packages directly with instant search and previews.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "Productivity";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "files";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.featured_hero = true;
        a.editorial_tag = "ESSENTIAL";
        a.accent_hex = "#007BFF";
        a.permissions = {"Wayland", "Home Directory Access"};
        a.install_ref = "files";
        out.push_back(std::move(a));
    }
    {
        StoreAppItem a;
        a.id = "flourish";
        a.session_app_id = "flourish";
        a.name = "Flourish";
        a.subtitle = "Fluid web browser with sidebar spaces, downloads & extensions";
        a.description = "Modern multi-tab browser built for FinnOS with smooth spring transitions, split view, built-in downloads manager, and Chrome extension support.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "Internet";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "flourish";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.featured_hero = true;
        a.editorial_tag = "FEATURED";
        a.accent_hex = "#0A84FF";
        a.permissions = {"Wayland", "Network", "Downloads"};
        a.install_ref = "flourish";
        out.push_back(std::move(a));
    }
    {
        StoreAppItem a;
        a.id = "terminal";
        a.session_app_id = "terminal";
        a.name = "Terminal";
        a.subtitle = "Low-latency native POSIX terminal emulator";
        a.description = "Clean, responsive terminal built with Fixel Display typography, scrollback, truecolor themes, and seamless shell integration.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "Developer";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "terminal";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.editorial_tag = "DEVELOPER PICK";
        a.accent_hex = "#0ea5e9";
        a.permissions = {"Wayland", "User Shell"};
        a.install_ref = "terminal";
        out.push_back(std::move(a));
    }
    {
        StoreAppItem a;
        a.id = "notes";
        a.session_app_id = "notes";
        a.name = "Notes";
        a.subtitle = "Distraction-free Markdown notes & scratchpad";
        a.description = "Instant startup, automatic saving, and crisp Fixel Display typography designed for everyday notes, code snippets, and plain-text documents.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "Productivity";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "notes";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.accent_hex = "#f59e0b";
        a.permissions = {"Wayland", "Documents Folder"};
        a.install_ref = "notes";
        out.push_back(std::move(a));
    }
    {
        StoreAppItem a;
        a.id = "viewer";
        a.session_app_id = "viewer";
        a.name = "Viewer";
        a.subtitle = "Instant image & media viewer";
        a.description = "Inspect PNG, JPEG, WebP, SVG, and high-DPI screenshots with smooth zoom, pan, and keyboard navigation.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "Media";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "viewer";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.accent_hex = "#ec4899";
        a.permissions = {"Wayland", "Read-Only Media"};
        a.install_ref = "viewer";
        out.push_back(std::move(a));
    }
    {
        StoreAppItem a;
        a.id = "monitor";
        a.session_app_id = "monitor";
        a.name = "Monitor";
        a.subtitle = "Real-time CPU, memory, thermal & process telemetry";
        a.description = "Inspect live system load, running processes, and memory pressure in a clean, minimal interface.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "System";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "monitor";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.accent_hex = "#14b8a6";
        a.permissions = {"Wayland", "System Telemetry (/proc)"};
        a.install_ref = "monitor";
        out.push_back(std::move(a));
    }
    {
        StoreAppItem a;
        a.id = "calculator";
        a.session_app_id = "calculator";
        a.name = "Calculator";
        a.subtitle = "Standard & scientific calculator with history";
        a.description = "Clean native calculator with keyboard entry, memory registers, scientific functions, and expression history.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "Utilities";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "calculator";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.accent_hex = "#334155";
        a.permissions = {"Wayland"};
        a.install_ref = "calculator";
        out.push_back(std::move(a));
    }
    {
        StoreAppItem a;
        a.id = "capture";
        a.session_app_id = "capture";
        a.name = "Capture";
        a.subtitle = "Instant screenshots, region grabs & screen recording";
        a.description = "Capture the whole screen, a window, or a region, annotate it, and save or copy the result without leaving the desktop.";
        a.developer = "FinnOS";
        a.version = "1.0.0";
        a.category = "Utilities";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "capture";

        a.verified = true;
        a.verified_source = "FinnOS";
        a.curated = true;
        a.accent_hex = "#8b5cf6";
        a.permissions = {"Wayland", "Screen Capture"};
        a.install_ref = "capture";
        out.push_back(std::move(a));
    }

    // ── Verified third-party app ─────────────────────────────────────────────
    // Pica by VOX ICARI. The catalogue pins the exact release archive: the
    // Store downloads it, checks this SHA-256 and installs the finnapp-v1
    // bundle into the user's home directory. Shipping a new release means a
    // new entry here, so every update passes FinnOS review.
    {
        StoreAppItem a;
        a.id = "pica";
        a.session_app_id = "pica";
        a.name = "Pica";
        a.subtitle = "WordPress writing app for editorial teams";
        a.description = "Writes articles in WordPress blocks, keeps drafts on this computer and hands posts in for review. Blocks stay untouched when they are not edited; published posts open read-only. This version edits block text as plain text and has no media library or export yet.";
        a.developer = "VOX ICARI";
        a.version = "0.1.1";
        a.category = "Productivity";
        a.ecosystem = StoreEcosystem::Native;
        a.icon = "pica";
        a.verified = true;
        a.verified_source = "VOX ICARI";
        a.curated = true;
        a.accent_hex = "#7546d7";
        a.size_label = "2.3 MB";
        a.permissions = {"Wayland", "Network", "Home Directory"};
        a.download_url = "https://github.com/oskar26/pica/releases/download/v0.1.1/pica-0.1.1-x86_64.finnapp";
        a.sha256 = "852a6fa7eb66f76f4e2b0724fc29b93c1f668fa7e79874570305128694ce8c28";
        a.screenshots = {
            "https://raw.githubusercontent.com/oskar26/pica/main/docs/screenshots/pica-editor.png",
            "https://raw.githubusercontent.com/oskar26/pica/main/docs/screenshots/pica-details.png",
        };
        out.push_back(std::move(a));
    }

    // ── Linux (Flatpak / Flathub) ────────────────────────────────────────────
    auto add_fp = [&](const char* fpid, const char* name, const char* sub, const char* dev,
                      const char* cat, const char* vsrc,
                      const char* hex, std::vector<std::string> perms, bool hero = false,
                      const char* tag = "") {
        StoreAppItem a;
        a.id = std::string("flatpak:") + fpid;
        a.install_ref = fpid;
        a.name = name;
        a.subtitle = sub;
        a.description = std::string(sub) + ". Installed and updated cleanly inside a user-level Flatpak sandbox from Flathub.";
        a.developer = dev;
        a.category = cat;
        a.ecosystem = StoreEcosystem::Flatpak;
        a.icon = "linux-app";
        // Curated Flathub suggestions: publisher domains are not verified
        // here, so no Verified Publisher claim is drawn for them, and no
        // nominal size is shown as if it were measured.
        a.verified = false;
        (void)vsrc;
        a.curated = true;
        a.featured_hero = hero;
        a.editorial_tag = tag;
        a.accent_hex = hex;
        a.permissions = std::move(perms);
        out.push_back(std::move(a));
    };

    add_fp("org.mozilla.firefox", "Firefox", "Fast, private web browser by Mozilla",
           "Mozilla", "Internet", "mozilla.org", "#f97316",
           {"Flatpak Sandbox", "Wayland", "Network", "Audio", "Downloads"},
           true, "EDITOR'S CHOICE");
    add_fp("com.visualstudio.code", "Visual Studio Code", "Code editing. Redefined.",
           "Microsoft", "Developer", "flathub.org", "#0284c7",
           {"Flatpak Sandbox", "Wayland", "Filesystem", "Network"}, false, "DEVELOPER");
    add_fp("org.gimp.GIMP", "GIMP", "Create images and edit photographs",
           "The GIMP Team", "Graphics", "gimp.org", "#8b5cf6",
           {"Flatpak Sandbox", "Wayland", "Host Files"});
    add_fp("com.obsproject.Studio", "OBS Studio", "Live streaming and screen recording",
           "OBS Project", "Media", "obsproject.com", "#334155",
           {"Flatpak Sandbox", "PipeWire ScreenCast", "Audio", "GPU"});
    add_fp("org.videolan.VLC", "VLC", "Play any video or audio format",
           "VideoLAN", "Media", "videolan.org", "#ea580c",
           {"Flatpak Sandbox", "Wayland", "Audio", "Media Files"});
    add_fp("org.blender.Blender", "Blender", "Free and open 3D creation suite",
           "Blender Foundation", "Graphics", "blender.org", "#d97706",
           {"Flatpak Sandbox", "Vulkan / OpenGL GPU", "Host Files"});

    return out;
}

}  // namespace finn::store
