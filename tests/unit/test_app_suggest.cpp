// Unit tests for the app-alternatives filename matcher.

#include "compat/app_suggest.hpp"

#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <regex>
#include <string>
#include <vector>

#include <unistd.h>

namespace {

#define CHECK(cond)                                                               \
    do {                                                                          \
        if (!(cond)) {                                                            \
            std::fprintf(stderr, "test_app_suggest FAILED: %s (line %d)\n",       \
                         #cond, __LINE__);                                        \
            return false;                                                         \
        }                                                                         \
    } while (0)

const char* kFixture =
    "# pattern\tclass\ttarget\twindows_name\treplacement_name\tnote\tsource\r\n"
    "vlc-[0-9.]+-win(32|64)\\.exe\tnative\torg.videolan.VLC\tVLC media player\tVLC\tAvailable for Linux\thttps://flathub.org/apps/org.videolan.VLC\r\n"
    "Firefox Setup [0-9.]+\\.exe\tnative\torg.mozilla.firefox\tMozilla Firefox\tFirefox\tAvailable for Linux\thttps://flathub.org/apps/org.mozilla.firefox\r\n"
    "Obsidian-[0-9.]+\\.exe\tnative\tmd.obsidian.Obsidian\tObsidian\tObsidian\tAvailable for Linux\thttps://flathub.org/apps/md.obsidian.Obsidian\r\n"
    "DiscordSetup\\.exe\tnative\tcom.discordapp.Discord\tDiscord\tDiscord\tAvailable for Linux\thttps://flathub.org/apps/com.discordapp.Discord\r\n"
    "SteamSetup\\.exe\tnative\tcom.valvesoftware.Steam\tSteam\tSteam\tAvailable for Linux\thttps://flathub.org/apps/com.valvesoftware.Steam\r\n"
    "AcroRdrDC[0-9]+_MUI\\.exe\tfinn\tviewer\tAdobe Acrobat Reader\tViewer\tPDF viewing is built in\thttps://get.adobe.com/reader/\r\n"
    "OfficeSetup\\.exe\talternative\torg.onlyoffice.desktopeditors\tMicrosoft 365\tONLYOFFICE Desktop Editors\tONLYOFFICE opens and edits Word, Excel and PowerPoint files on Linux.\thttps://flathub.org/apps/org.onlyoffice.desktopeditors\r\n"
    "avast_free_antivirus_setup_online\\.exe\tskip\t\tAvast Free Antivirus\t\tAntivirus is not needed on Linux. Your distribution already protects files you open.\thttps://www.avast.com/\r\n";

std::string write_fixture() {
    const std::string path = "/tmp/finn-test-app-suggest-" +
                             std::to_string(static_cast<long long>(getpid())) + ".tsv";
    std::ofstream out(path, std::ios::binary);
    out << kFixture;
    out.close();
    return path;
}

bool expect_native(const std::string& list, const std::string& filename,
                   const std::string& target) {
    const auto s = finn::compat::find_app_suggestion(filename, list);
    CHECK(s.cls == finn::compat::AppSuggestionClass::Native);
    CHECK(s.target == target);
    CHECK(finn::compat::app_suggestion_class_name(s.cls) == "native");
    return true;
}

bool test_matches(const std::string& list) {
    CHECK(expect_native(list, "vlc-3.0.24-win64.exe", "org.videolan.VLC"));
    CHECK(expect_native(list, "vlc-3.0.24-win32.exe", "org.videolan.VLC"));
    CHECK(expect_native(list, "Firefox Setup 162.0.exe", "org.mozilla.firefox"));
    CHECK(expect_native(list, "Firefox Setup 162.0 (1).exe", "org.mozilla.firefox"));
    CHECK(expect_native(list, "Obsidian-1.15.1.exe", "md.obsidian.Obsidian"));
    CHECK(expect_native(list, "DiscordSetup.exe", "com.discordapp.Discord"));
    CHECK(expect_native(list, "SteamSetup.exe", "com.valvesoftware.Steam"));

    const auto acrobat = finn::compat::find_app_suggestion("AcroRdrDC2600322210_MUI.exe", list);
    CHECK(acrobat.cls == finn::compat::AppSuggestionClass::Finn);
    CHECK(acrobat.target == "viewer");
    CHECK(!acrobat.note.empty());

    const auto office = finn::compat::find_app_suggestion("OfficeSetup.exe", list);
    CHECK(office.cls == finn::compat::AppSuggestionClass::Alternative);
    CHECK(office.target == "org.onlyoffice.desktopeditors");

    const auto avast = finn::compat::find_app_suggestion(
        "avast_free_antivirus_setup_online.exe", list);
    CHECK(avast.cls == finn::compat::AppSuggestionClass::Skip);
    CHECK(avast.target.empty());
    CHECK(!avast.note.empty());

    return true;
}

bool test_non_matches(const std::string& list) {
    for (const char* name : {"setup.exe", "install.exe", "chromedriver.exe", "my-vlc.exe"}) {
        const auto s = finn::compat::find_app_suggestion(name, list);
        CHECK(!s.matched());
    }

    // Generic driver installers are still matched by their own row, but a
    // plain setup.exe must never be pulled in by the VLC/Firefox patterns.
    const auto wine = finn::compat::suggest_for_path(
        "/home/alice/.local/share/finn/wine/drive_c/Program Files/VLC/vlc-3.0.24-win64.exe",
        list);
    CHECK(!wine.matched());

    const auto missing = finn::compat::find_app_suggestion(
        "vlc-3.0.24-win64.exe", "/tmp/finn-app-suggest-does-not-exist.tsv");
    CHECK(!missing.matched());

    return true;
}

bool test_normalisation() {
    CHECK(finn::compat::normalise_installer_filename("Setup (1).exe") == "Setup.exe");
    CHECK(finn::compat::normalise_installer_filename("App (12).msi") == "App.msi");
    CHECK(finn::compat::normalise_installer_filename("App (1).tar.gz") == "App (1).tar.gz");
    return true;
}


bool test_all_patterns_compile() {
    std::string list = "../../assets/app-alternatives.tsv";
    if (!std::ifstream(list)) list = "assets/app-alternatives.tsv";
    std::ifstream in(list);
    if (!in) return true;  // test_shipped_list reports the skip.

    std::size_t rows = 0;
    std::string line;
    while (std::getline(in, line)) {
        if (line.empty() || line[0] == '#') continue;
        std::vector<std::string> fields;
        std::size_t start = 0;
        while (true) {
            const std::size_t tab = line.find('\t', start);
            fields.push_back(line.substr(start, tab == std::string::npos ? tab : tab - start));
            if (tab == std::string::npos) break;
            start = tab + 1;
        }
        CHECK(fields.size() == 7);
        std::regex re;
        try {
            re = std::regex(fields[0], std::regex::ECMAScript | std::regex::icase);
        } catch (const std::regex_error&) {
            std::fprintf(stderr, "bad C++ regex: %s\n", fields[0].c_str());
            return false;
        }
        CHECK(!std::regex_match(std::string("setup.exe"), re));
        CHECK(!std::regex_match(std::string("install.exe"), re));
        ++rows;
    }
    CHECK(rows >= 200);
    return true;
}

bool test_shipped_list() {
    // The real list is what the Store reads after installation. Keep a smoke
    // test on it so a bad merge cannot ship silently.
    std::string list = "../../assets/app-alternatives.tsv";
    if (!std::ifstream(list)) list = "assets/app-alternatives.tsv";
    if (!std::ifstream(list)) {
        std::puts("test_app_suggest: shipped list not found, skipping smoke test");
        return true;
    }

    CHECK(expect_native(list, "ChromeSetup.exe", "com.google.Chrome"));
    CHECK(expect_native(list, "Firefox Setup 162.0.exe", "org.mozilla.firefox"));
    CHECK(expect_native(list, "vlc-3.0.24-win64.exe", "org.videolan.VLC"));

    const auto acrobat = finn::compat::find_app_suggestion("AcroRdrDC2600322210_MUI.exe", list);
    CHECK(acrobat.cls == finn::compat::AppSuggestionClass::Finn);
    CHECK(acrobat.target == "viewer");

    const auto office = finn::compat::find_app_suggestion("OfficeSetup.exe", list);
    CHECK(office.cls == finn::compat::AppSuggestionClass::Alternative);
    CHECK(office.target == "org.onlyoffice.desktopeditors");

    const auto avast = finn::compat::find_app_suggestion(
        "avast_free_antivirus_setup_online.exe", list);
    CHECK(avast.cls == finn::compat::AppSuggestionClass::Skip);
    CHECK(!avast.note.empty());

    for (const char* name : {"setup.exe", "install.exe", "chromedriver.exe", "my-vlc.exe"}) {
        CHECK(!finn::compat::find_app_suggestion(name, list).matched());
    }
    return true;
}

}  // namespace

int main() {
    const std::string fixture = write_fixture();
    const bool ok = test_matches(fixture) && test_non_matches(fixture) &&
                    test_normalisation() && test_all_patterns_compile() &&
                    test_shipped_list();
    std::remove(fixture.c_str());
    if (!ok) return 1;
    std::puts("test_app_suggest OK");
    return 0;
}
