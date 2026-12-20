// Headless ASan/UBSan unit tests for Finn Store providers:
//   - Protobuf wire codec (varint, fixed32, length-delimited)
//   - Aurora anonymous dispenser JSON & Google Play FDFE Item/Delivery protobufs
//   - Flathub API v2 hits/appstream JSON & flatpak updates parsing
//   - winget.run search JSON & microsoft/winget-pkgs YAML manifest parsing
//   - Curated multi-ecosystem catalog separation integrity

#include "providers/aurora_play_provider.hpp"
#include "providers/curated_catalog.hpp"
#include "providers/flathub_provider.hpp"
#include "providers/install_telemetry.hpp"
#include "providers/protobuf_wire.hpp"
#include "providers/store_categories.hpp"
#include "providers/store_reviews.hpp"
#include "providers/store_search.hpp"
#include "providers/winget_provider.hpp"

#include <cstdio>
#include <string>
#include <vector>

namespace {

#define CHECK(cond)                                                               \
    do {                                                                          \
        if (!(cond)) {                                                            \
            std::fprintf(stderr, "test_store FAILED: %s (line %d)\n", #cond, __LINE__); \
            return false;                                                         \
        }                                                                         \
    } while (0)

bool test_protobuf_and_aurora_play() {
    using namespace finn::store;
    // 1. Dispenser JSON parsing
    const std::string disp_json =
        R"({"email":"anon@auroraoss.com","auth":"tok_abc123","gsfId":"3928174650","deviceCheckInConsistencyToken":"chk_xyz"})";
    const auto auth = parse_aurora_dispenser_json(disp_json);
    CHECK(auth.authenticated);
    CHECK(auth.auth_token == "tok_abc123");
    CHECK(auth.gsf_id == "3928174650");
    CHECK(build_play_fdfe_headers(auth).size() >= 5);
    CHECK(build_aurora_device_properties_json("arm64-v8a").find("arm64-v8a") != std::string::npos);

    // 2. Synthesize a Google Play FDFE ResponseWrapper -> Item protobuf
    std::string app_details;
    pb::encode_bytes_field(&app_details, 1, "Signal Foundation");
    pb::encode_bytes_field(&app_details, 4, "7.24.2");
    pb::encode_varint_field(&app_details, 9, 64 * 1024 * 1024ULL);
    pb::encode_bytes_field(&app_details, 10, "android.permission.INTERNET");

    std::string details;
    pb::encode_bytes_field(&details, 1, app_details);

    std::string rating;
    pb::encode_float_field(&rating, 2, 4.75f);
    pb::encode_varint_field(&rating, 3, 2100000);

    std::string icon_img;
    pb::encode_varint_field(&icon_img, 1, 4);
    pb::encode_bytes_field(&icon_img, 5, "https://play-lh.googleusercontent.com/signal-icon.png");

    std::string doc;
    pb::encode_bytes_field(&doc, 1, "org.thoughtcrime.securesms");
    pb::encode_bytes_field(&doc, 5, "Signal Private Messenger");
    pb::encode_bytes_field(&doc, 6, "Signal Foundation");
    pb::encode_bytes_field(&doc, 7, "Private encrypted messaging");
    pb::encode_bytes_field(&doc, 10, icon_img);
    pb::encode_bytes_field(&doc, 13, details);
    pb::encode_bytes_field(&doc, 15, rating);

    std::string wrapper;
    pb::encode_bytes_field(&wrapper, 1, doc);

    const auto items = parse_play_fdfe_items_protobuf(wrapper);
    CHECK(items.size() == 1);
    CHECK(items[0].id == "android:org.thoughtcrime.securesms");
    CHECK(items[0].name == "Signal Private Messenger");
    CHECK(items[0].version == "7.24.2");
    CHECK(items[0].rating > 4.7 && items[0].rating < 4.8);
    CHECK(items[0].icon == "https://play-lh.googleusercontent.com/signal-icon.png");
    CHECK(!items[0].permissions.empty());

    // 3. Synthesize a Google Play DeliveryResponse with base APK + split APK
    std::string cookie;
    pb::encode_bytes_field(&cookie, 1, "MarketDA");
    pb::encode_bytes_field(&cookie, 2, "cookie_secret_val");

    std::string split_arm64;
    pb::encode_bytes_field(&split_arm64, 1, "config.arm64_v8a");
    pb::encode_varint_field(&split_arm64, 2, 12345678);
    pb::encode_bytes_field(&split_arm64, 5, "https://play.googleapis.com/download/split-arm64.apk");

    std::string delivery_data;
    pb::encode_varint_field(&delivery_data, 1, 50000000);
    pb::encode_bytes_field(&delivery_data, 3, "https://play.googleapis.com/download/base.apk");
    pb::encode_bytes_field(&delivery_data, 5, cookie);
    pb::encode_bytes_field(&delivery_data, 15, split_arm64);

    std::string deliv_wrap;
    pb::encode_bytes_field(&deliv_wrap, 1, delivery_data);

    const auto bundle = parse_play_delivery_protobuf(deliv_wrap, "org.thoughtcrime.securesms");
    CHECK(bundle.ok);
    CHECK(bundle.base_apk.download_url == "https://play.googleapis.com/download/base.apk");
    CHECK(bundle.cookie_name == "MarketDA");
    CHECK(bundle.splits.size() == 1);
    CHECK(bundle.splits[0].name == "config.arm64_v8a.apk");
    return true;
}

bool test_flathub_and_winget_parsers() {
    using namespace finn::store;
    const std::string fh_json = R"({
      "hits": [
        {
          "app_id": "org.mozilla.firefox",
          "name": "Firefox",
          "summary": "Fast, Private & Safe Web Browser",
          "developer_name": "Mozilla",
          "icon": "https://dl.flathub.org/media/firefox.png",
          "categories": ["Network", "WebBrowser"],
          "keywords": ["browser", "privacy"],
          "verification_verified": true,
          "verification_website": "mozilla.org"
        }
      ]
    })";
    auto fh = parse_flathub_hits_json(fh_json);
    CHECK(fh.size() == 1);
    CHECK(fh[0].id == "flatpak:org.mozilla.firefox");
    CHECK(fh[0].verified);
    CHECK(fh[0].verified_source == "mozilla.org");
    CHECK(fh[0].categories.size() == 2);
    CHECK(fh[0].category == "Network");
    CHECK(fh[0].keywords.find("privacy") != std::string::npos);
    // Flathub reports no rating: the parser must leave it unrated.
    CHECK(fh[0].rating == 0.0);
    CHECK(fh[0].review_count == 0);

    // A null release description ahead of the real one must not shadow it.
    const std::string appstream = R"({"releases":[{"version":"132.0","description":null}],"content_rating_details":{"en_US":{"minimumAge":3,"minimumAgeText":"Early Childhood","categories":[{"description":"No way to chat"}]}},"version":"132.0","description":"<p>Browse freely and privately every day.</p>","categories":["Network","WebBrowser"],"keywords":["explorer"],"screenshots":[{"sizes":[{"src":"https://dl.flathub.org/shot1.png"}]}]})";
    CHECK(enrich_flathub_appstream_json(appstream, &fh[0]));
    CHECK(fh[0].version == "132.0");
    CHECK(fh[0].description.find("Browse freely") != std::string::npos);
    CHECK(fh[0].screenshots.size() == 1);
    CHECK(fh[0].content_rating == "Early Childhood");
    CHECK(fh[0].keywords == "explorer");
    CHECK(fh[0].reviews.empty());

    const auto upd = parse_flatpak_updates_output("org.mozilla.firefox\t132.0\ncom.obsproject.Studio\t31.0\n");
    CHECK(upd.size() == 2);

    const std::string wg_yaml =
        "PackageIdentifier: 7zip.7zip\n"
        "PackageVersion: 24.08\n"
        "InstallerType: exe\n"
        "Installers:\n"
        "  - Architecture: x86\n"
        "    InstallerUrl: https://www.7-zip.org/a/7z2408.exe\n"
        "    InstallerSha256: 1111111111111111111111111111111111111111111111111111111111111111\n"
        "  - Architecture: x64\n"
        "    InstallerUrl: https://www.7-zip.org/a/7z2408-x64.exe\n"
        "    InstallerSha256: AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n";
    const auto mf = parse_winget_installer_yaml(wg_yaml);
    CHECK(mf.valid);
    CHECK(mf.architecture == "x64");
    CHECK(mf.installer_url == "https://www.7-zip.org/a/7z2408-x64.exe");
    CHECK(mf.sha256.size() == 64);
    return true;
}

bool test_curated_catalog_ecosystems() {
    const auto cat = finn::store::build_curated_catalog();
    int n_native = 0, n_fp = 0, n_and = 0, n_win = 0;
    for (const auto& a : cat) {
        if (a.ecosystem == finn::store::StoreEcosystem::Native) ++n_native;
        else if (a.ecosystem == finn::store::StoreEcosystem::Flatpak) ++n_fp;
        else if (a.ecosystem == finn::store::StoreEcosystem::Android) ++n_and;
        else if (a.ecosystem == finn::store::StoreEcosystem::Windows) ++n_win;
    }
    CHECK(n_native >= 6);
    CHECK(n_fp >= 6);
    CHECK(n_and == 0);
    CHECK(n_win == 0);

    // Verified third-party entry: Pica by VOX ICARI, pinned to one release archive.
    const finn::store::StoreAppItem* pica = nullptr;
    for (const auto& a : cat) {
        if (a.id == "pica") pica = &a;
    }
    CHECK(pica != nullptr);
    CHECK(pica->ecosystem == finn::store::StoreEcosystem::Native);
    CHECK(pica->developer == "VOX ICARI");
    CHECK(pica->verified);
    CHECK(pica->verified_source == "VOX ICARI");
    CHECK(pica->curated);
    CHECK(pica->icon == "pica");
    CHECK(pica->version == "0.1.1");
    CHECK(!pica->download_url.empty());
    CHECK(pica->download_url.rfind(
              "https://github.com/oskar26/pica/releases/download/v0.1.1/", 0) == 0);
    CHECK(pica->download_url.size() > 8 &&
          pica->download_url.substr(pica->download_url.size() - 8) == ".finnapp");
    CHECK(pica->sha256.size() == 64);
    for (char c : pica->sha256) {
        CHECK((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'));
    }
    CHECK(pica->size_label.find("MB") != std::string::npos);
    CHECK(!pica->screenshots.empty());
    return true;
}

bool test_install_telemetry_parsers() {
    using namespace finn::store;

    // Flatpak 1.18 TTY progress line with CSI, OSC 9;4 progress, non-breaking space, speed, and ETA
    const std::string fp_tty =
        "\x1b[2K\rInstalling 1/3\xe2\x80\xa6 \x1b[2m\xe2\x96\x88\xe2\x96\x88\xe2\x96\x88\xe2\x96\x88\xe2\x96\x88\xe2\x96\x8e\x1b[22m"
        "                29%  1.7\xc2\xa0MB/s  00:58\x1b]9;4;1;29\x1b\\\x1b[6n";
    const auto s1 = parse_flatpak_progress(fp_tty);
    CHECK(s1.matched);
    CHECK(s1.step == 1);
    CHECK(s1.total == 3);
    CHECK(s1.percent == 29);
    CHECK(s1.speed == "1.7 MB/s");
    CHECK(s1.eta == "58s");

    // Flatpak multi-line tail takes the latest record, normalizes kB/s and HH:MM:SS ETA
    const std::string fp_multi =
        "Installing 1/7...   5%  450 kB/s  02:10\n"
        "Installing 2/7...  80%  1.25 GiB/s  01:02:05\n";
    const auto s2 = parse_flatpak_progress(fp_multi);
    CHECK(s2.matched);
    CHECK(s2.step == 2);
    CHECK(s2.total == 7);
    CHECK(s2.percent == 80);
    CHECK(s2.speed == "1.25 GB/s");
    CHECK(s2.eta == "1h 2m");

    // Flatpak line without speed/ETA or 0 bytes/s reports empty speed (never faked)
    const auto s3 = parse_flatpak_progress("Installing 1/7...  5%  0 bytes/s  00:45\n");
    CHECK(s3.matched);
    CHECK(s3.percent == 5);
    CHECK(s3.speed.empty());
    CHECK(s3.eta == "45s");

    // Non-UTF-8 ASCII locale turns GLib NBSP into '?' — parser still recovers MB/s
    const auto s4 = parse_flatpak_progress("Installing 1/3...  48%  1.7?MB/s  00:22\n");
    CHECK(s4.matched);
    CHECK(s4.speed == "1.7 MB/s");
    CHECK(s4.eta == "22s");

    // aria2c parallel download progress with DL speed and ETA
    const auto a1 = parse_aria2_progress("[#1abcde 12MiB/100MiB(12%) CN:16 DL:14.2MiB ETA:1m12s]");
    CHECK(a1.matched);
    CHECK(a1.has_percent);
    CHECK(a1.percent == 12);
    CHECK(a1.speed == "14.2 MB/s");
    CHECK(a1.eta == "1m 12s");

    // HTTP speed & ETA formatting
    CHECK(format_speed_bps(15.5 * 1024.0 * 1024.0) == "15.5 MB/s");
    CHECK(format_speed_bps(512.0 * 1024.0) == "512 KB/s");
    CHECK(format_speed_bps(0.0).empty());
    CHECK(compute_eta_seconds(50 * 1024 * 1024, 100 * 1024 * 1024, 10.0) == 10);
    CHECK(format_eta_seconds(10) == "10s");
    CHECK(format_eta_seconds(75) == "1m 15s");
    CHECK(compute_eta_seconds(0, 100, 5.0) == -1);

    // Resume Range header + EMA-smoothed live speed
    CHECK(resume_range_header(0).empty());
    CHECK(resume_range_header(-5).empty());
    CHECK(resume_range_header(1024) == "bytes=1024-");
    CHECK(ema_speed_bps(0.0, 100.0) == 100.0);
    CHECK(ema_speed_bps(100.0, 200.0, 0.5) == 150.0);
    CHECK(ema_speed_bps(100.0, -1.0) == 100.0);
    return true;
}

bool test_store_categories() {
    using namespace finn::store;
    CHECK(canonical_category_id("Office") == "productivity");
    CHECK(canonical_category_id("Productivity") == "productivity");
    CHECK(canonical_category_id("Development") == "development");
    CHECK(canonical_category_id("Developer") == "development");
    CHECK(canonical_category_id("Graphics") == "graphics");
    CHECK(canonical_category_id("AudioVideo") == "audio-video");
    CHECK(canonical_category_id("Audio & Video") == "audio-video");
    CHECK(canonical_category_id("Media") == "audio-video");
    CHECK(canonical_category_id("Game") == "games");
    CHECK(canonical_category_id("Network") == "internet");
    CHECK(canonical_category_id("WebBrowser") == "internet");
    CHECK(canonical_category_id("Chat") == "internet");
    CHECK(canonical_category_id("Utility") == "utilities");
    CHECK(canonical_category_id("System") == "system");
    CHECK(canonical_category_id("Education") == "education");
    CHECK(canonical_category_id("Science") == "science");
    CHECK(canonical_category_id("Internet") == "internet");
    // Unknown/empty values fall to the catch-all, never a guessed shelf.
    CHECK(canonical_category_id("Weather") == "apps");
    CHECK(canonical_category_id("") == "apps");
    CHECK(primary_canonical_category({"WebBrowser", "Network"}) == "internet");
    CHECK(primary_canonical_category({"SomethingOdd", "Game"}) == "games");
    CHECK(primary_canonical_category({}) == "apps");

    CHECK(flathub_collection_for_category("productivity") == "Office");
    CHECK(flathub_collection_for_category("audio-video") == "AudioVideo");
    CHECK(flathub_collection_for_category("games") == "Game");
    CHECK(flathub_collection_for_category("internet") == "Network");
    CHECK(flathub_collection_for_category("all").empty());
    CHECK(is_special_collection("popular"));
    CHECK(is_special_collection("recently-updated"));
    CHECK(!is_special_collection("Office"));
    for (const auto& def : store_categories()) {
        CHECK(category_label_for(def.id) == def.label);
        CHECK(!category_icon_for(def.id).empty());
        CHECK(!flathub_collection_for_category(def.id).empty());
    }
    return true;
}

bool test_store_search_scoring() {
    using namespace finn::store;
    const auto toks = search_tokens("  Visual   Studio Code! ");
    CHECK(toks.size() == 3);
    CHECK(toks[0] == "visual" && toks[2] == "code");
    CHECK(search_tokens("!!!").empty());

    const int named = search_score(toks, "Visual Studio Code", "", "Microsoft", "", "", "");
    const int scattered =
        search_score(toks, "Editor", "visual code studio stuff", "", "", "", "");
    CHECK(named > 0);
    CHECK(named > scattered);  // name prefix + phrase beats summary mentions

    // AND semantics: every token must match somewhere.
    CHECK(search_score(search_tokens("visual blender"), "Visual Studio Code", "", "", "", "", "") == -1);
    // Developer-only match still counts, below a name match.
    const int dev = search_score(search_tokens("mozilla"), "Firefox", "Browser", "Mozilla", "", "", "");
    const int by_name = search_score(search_tokens("firefox"), "Firefox", "Browser", "Mozilla", "", "", "");
    CHECK(dev > 0 && by_name > dev);
    // Keywords participate (AppStream keywords are a search aid).
    CHECK(search_score(search_tokens("privacy"), "Firefox", "Browser", "", "", "privacy security", "") > 0);
    CHECK(search_score(search_tokens(""), "Anything", "", "", "", "", "") == 0);
    return true;
}

bool test_store_reviews_parser() {
    using namespace finn::store;
    const std::string payload = R"({"reviews":[
      {"author":"Ada","rating":5,"text":"Best browser, zero fuss.","date":"2026-11-02"},
      {"name":"Ben","stars":4,"body":"Fast, but sync took a day."},
      {"user_name":"Cid","score":"3","comment":"Fine for banking."},
      {"author":"Dee","text":"No rating, just words."},
      {"rating":0,"text":""}
    ]})";
    const auto reviews = parse_provider_reviews(payload, "ExampleStore");
    CHECK(reviews.size() == 4);
    CHECK(reviews[0].author == "Ada");
    CHECK(reviews[0].rating == 5.0);
    CHECK(reviews[0].source == "ExampleStore");
    CHECK(reviews[0].date == "2026-11-02");
    CHECK(reviews[1].text.find("sync") != std::string::npos);
    CHECK(reviews[2].rating == 3.0);
    CHECK(reviews[3].rating == 0.0);

    const auto dist = star_distribution(reviews);
    CHECK(dist[0] == 1);  // 5 stars
    CHECK(dist[1] == 1);  // 4 stars
    CHECK(dist[2] == 1);  // 3 stars
    CHECK(dist[3] == 0 && dist[4] == 0);

    // No reviews field (today's Flathub payloads): nothing invented.
    CHECK(parse_provider_reviews(R"({"name":"Firefox"})", "Flathub").empty());
    return true;
}

}  // namespace

int main() {
    bool ok = true;
    ok &= test_protobuf_and_aurora_play();
    ok &= test_flathub_and_winget_parsers();
    ok &= test_curated_catalog_ecosystems();
    ok &= test_install_telemetry_parsers();
    ok &= test_store_categories();
    ok &= test_store_search_scoring();
    ok &= test_store_reviews_parser();
    if (!ok) return 1;
    std::puts("test_store: ok");
    return 0;
}
