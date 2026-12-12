// Host tests for the shared macOS menu-bar wire format (common/macos_menu_bar.hpp).
#include "common/macos_menu_bar.hpp"

#include <cstdio>
#include <string>
#include <sys/wait.h>
#include <unistd.h>

#define CHECK(cond)                                                            \
    do {                                                                       \
        if (!(cond)) {                                                         \
            std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond); \
            return 1;                                                          \
        }                                                                      \
    } while (0)

using namespace finn::macos_menu;

static MenuBar sample_bar() {
    MenuBar bar;
    bar.app_name = "Itsycal";
    bar.pid = 4242;
    bar.sequence = 7;
    Item app{"Itsycal", "", true, false,
             {{"About Itsycal", "", true, false, {}},
              {"", "", true, true, {}},
              {"Quit Itsycal", "q", true, false, {}}}};
    Item file{"File", "", true, false,
              {{"New Event", "n", true, false, {}},
               {"Export…", "", false, false,
                {{"ICS", "", true, false, {}}, {"CSV", "", true, false, {}}}}}};
    bar.items = {app, file};
    return bar;
}

int main() {
    CHECK(!publisher_alive(0) && !publisher_alive(-1));
    CHECK(publisher_alive(::getpid()));
    const auto pid = ::fork();
    CHECK(pid >= 0);
    if (pid == 0) ::_exit(0);
    CHECK(::waitpid(pid, nullptr, 0) == pid);
    CHECK(!publisher_alive(pid));
    // Round-trip: structure, flags, shortcuts and ordering survive.
    const MenuBar bar = sample_bar();
    const std::string text = serialize(bar);
    const auto parsed = parse(text);
    CHECK(parsed.has_value());
    CHECK(parsed->app_name == "Itsycal");
    CHECK(parsed->pid == 4242);
    CHECK(parsed->sequence == 7);
    CHECK(parsed->items.size() == 2);
    CHECK(parsed->items[0].title == "Itsycal");
    CHECK(parsed->items[0].children.size() == 3);
    CHECK(parsed->items[0].children[1].separator);
    CHECK(parsed->items[0].children[2].key_equivalent == "q");
    CHECK(!parsed->items[1].children[1].enabled);
    CHECK(parsed->items[1].children[1].children.size() == 2);

    // Serializing the parsed tree reproduces the identical bytes.
    CHECK(serialize(*parsed) == text);

    // Path lookup follows dotted indexes; bad paths resolve to nothing.
    CHECK(find_by_path(*parsed, "0.2") != nullptr);
    CHECK(find_by_path(*parsed, "0.2")->title == "Quit Itsycal");
    CHECK(find_by_path(*parsed, "1.1.1")->title == "CSV");
    CHECK(find_by_path(*parsed, "2") == nullptr);
    CHECK(find_by_path(*parsed, "0.9") == nullptr);
    CHECK(find_by_path(*parsed, "") == nullptr);
    CHECK(find_by_path(*parsed, "01") == nullptr);
    CHECK(find_by_path(*parsed, "0..1") == nullptr);
    CHECK(find_by_path(*parsed, "-1") == nullptr);
    CHECK(find_by_path(*parsed, "0.2.") == nullptr);

    // Titles containing TSV-significant bytes cannot forge fields or lines.
    MenuBar nasty;
    nasty.app_name = "A\tB\nC%D";
    nasty.pid = 9;
    nasty.items = {Item{"x\ty\nz%09w", "a\tb", true, false, {}}};
    const auto nasty_parsed = parse(serialize(nasty));
    CHECK(nasty_parsed.has_value());
    CHECK(nasty_parsed->app_name == "A\tB\nC%D");
    CHECK(nasty_parsed->items[0].title == "x\ty\nz%09w");
    CHECK(nasty_parsed->items[0].key_equivalent == "a\tb");
    // The forged "%09" in the raw title stays literal text, not a tab.
    CHECK(nasty_parsed->items[0].title.find("\t") != std::string::npos);
    CHECK(serialize(*nasty_parsed) == serialize(nasty));

    // Many siblings force vector reallocation while the tree is rebuilt;
    // every item must land at its own path regardless.
    MenuBar wide;
    wide.pid = 5;
    for (int i = 0; i < 120; ++i) {
        Item top{"Menu" + std::to_string(i), "", true, false, {}};
        for (int j = 0; j < 20; ++j) {
            top.children.push_back(
                Item{"Item" + std::to_string(j), "", true, false, {}});
        }
        wide.items.push_back(std::move(top));
    }
    const auto wide_parsed = parse(serialize(wide));
    CHECK(wide_parsed.has_value());
    CHECK(wide_parsed->items.size() == 120);
    CHECK(wide_parsed->items[119].children[19].title == "Item19");
    CHECK(find_by_path(*wide_parsed, "119.19") != nullptr);
    CHECK(serialize(*wide_parsed) == serialize(wide));

    // Malformed input is rejected whole, never half-parsed.
    CHECK(!parse("").has_value());
    CHECK(!parse("garbage\n").has_value());
    CHECK(!parse("finn-macos-menu\t2\t5\t1\tApp\n").has_value());
    CHECK(!parse("finn-macos-menu\t1\t0\t1\tApp\n").has_value());
    CHECK(!parse("finn-macos-menu\t1\t5\t1\tApp\nitem\t9\t0\t-\t\tT\n").has_value());
    CHECK(!parse("finn-macos-menu\t1\t5\t1\tApp\nitem\t0\t1\t-\t\tT\n").has_value());
    CHECK(!parse("finn-macos-menu\t1\t5\t1\tApp\nitem\t0\t0\tX\t\tT\n").has_value());
    CHECK(!parse("finn-macos-menu\t1\t5\t1\tApp\nitem\t0\t0\t-\t\tBad%ZZ\n").has_value());
    CHECK(!parse("finn-macos-menu\t1\t5\t1\tApp\nitem\t0\t0\t-\t\tBad%\n").has_value());
    CHECK(!parse("finn-macos-menu\t1\t5\t1\tApp%XX\n").has_value());

    // Action files: pid and path round-trip; foreign shapes are refused.
    const auto action = parse_action(serialize_action(4242, "0.2"));
    CHECK(action.has_value());
    CHECK(action->pid == 4242);
    CHECK(!action->status);
    CHECK(action->path == "0.2");
    CHECK(action->indexes == std::vector<int>({0, 2}));
    const auto saction = parse_action(serialize_action(true, 4242, 1, "0.2.3"));
    CHECK(saction.has_value());
    CHECK(saction->status && saction->status_index == 1);
    CHECK(saction->indexes == std::vector<int>({0, 2, 3}));
    const auto baction = parse_action(serialize_status_button_action(4242, 2));
    CHECK(baction.has_value());
    CHECK(baction->status_button && baction->status_index == 2 && baction->pid == 4242);
    CHECK(!parse_action("").has_value());
    CHECK(!parse_action("finn-macos-menu-action\t1\t0\t0.2\n").has_value());
    CHECK(!parse_action("finn-macos-menu-action\t1\t42\t\n").has_value());
    CHECK(!parse_action("finn-macos-menu-action\t1\t42\t0.2\textra\n").has_value());
    CHECK(!parse_action("finn-macos-menu-action\t1\t42\tx\t0\t0.2\n").has_value());
    CHECK(!parse_action(serialize(bar)).has_value());

    // Status menus: two items, second with a nested submenu + separator.
    StatusMenuBar sb;
    sb.pid = 777;
    sb.sequence = 3;
    sb.menus.push_back(StatusMenu{"", {Item{"Prefs", "", true, false, {}}}, false, ""});
    sb.menus[0].has_image = true;
    sb.menus[0].image_path = "/tmp/icon\t.png";
    sb.menus.push_back(StatusMenu{"Mon 7 Dec", {
        Item{"Open Calendar", "", true, false, {}},
        Item{"", "", true, true, {}},
        Item{"More", "", true, false, {Item{"Sub", "m", true, false, {}}}}}, false, ""});
    const std::string stext = serialize_status(sb);
    const auto spars = parse_status(stext);
    CHECK(spars.has_value());
    CHECK(spars->pid == 777 && spars->sequence == 3);
    CHECK(spars->menus.size() == 2);
    CHECK(spars->menus[0].has_image && spars->menus[0].image_path == "/tmp/icon\t.png");
    CHECK(!spars->menus[1].has_image && spars->menus[1].image_path.empty());
    CHECK(spars->menus[1].title == "Mon 7 Dec");
    CHECK(spars->menus[1].items.size() == 3);
    CHECK(spars->menus[1].items[1].separator);
    CHECK(spars->menus[1].items[2].children.size() == 1);
    CHECK(serialize_status(*spars) == stext);
    std::string rgba(10, '\0');
    rgba[0] = 2;
    rgba[1] = 1;
    CHECK(valid_status_pixels(rgba, false));
    CHECK(!valid_status_pixels(rgba, true));
    CHECK(!valid_status_pixels(rgba.substr(0, 9), false));
    CHECK(!valid_status_pixels(rgba + "x", false));
    CHECK(!valid_status_pixels("", true));
    CHECK(!valid_status_pixels("x", true));
    CHECK(!valid_status_pixels(std::string(2, '\0'), false));
    std::string alpha(2 + kStatusMaxWidth * kStatusMaxHeight, char(255));
    alpha[0] = static_cast<char>(kStatusMaxWidth);
    alpha[1] = kStatusMaxHeight;
    CHECK(valid_status_pixels(alpha, true));
    alpha[0] = static_cast<char>(kStatusMaxWidth + 1);
    alpha.append(kStatusMaxHeight, char(255));
    CHECK(!valid_status_pixels(alpha, true));
    alpha[0] = 1;
    alpha[1] = kStatusMaxHeight + 1;
    alpha.resize(3 + kStatusMaxHeight);
    CHECK(!valid_status_pixels(alpha, true));
    sb.menus[0].image_path = std::string(kStatusMask) + "AgEA/w==";
    sb.menus[1].has_image = true;
    sb.menus[1].image_path = std::string(kStatusBitmap) + "AgEAAAAAAAAAAA==";
    const auto icons = parse_status(serialize_status(sb));
    CHECK(icons && icons->menus.size() == 2);
    CHECK(icons->menus[0].image_path == sb.menus[0].image_path);
    CHECK(icons->menus[1].image_path == sb.menus[1].image_path);
    CHECK(!parse_status("").has_value());
    CHECK(!parse_status("finn-macos-status\t1\t0\t1\n").has_value());
    CHECK(!parse_status("finn-macos-status\t1\t7\t1\nstatus\t1\tT\n").has_value());
    CHECK(!parse_status(serialize(bar)).has_value());

    // Transient popup: position + items round-trip; bad headers refused.
    PopupMenu pop;
    pop.pid = 99;
    pop.sequence = 5;
    pop.x = 640;
    pop.y = 28;
    pop.items = {Item{"Open Calendar", "", true, false, {}}};
    const std::string pop_text = serialize_popup(pop);
    const auto pop_parsed = parse_popup(pop_text);
    CHECK(pop_parsed.has_value());
    CHECK(pop_parsed->x == 640 && pop_parsed->y == 28);
    CHECK(pop_parsed->items.size() == 1);
    CHECK(serialize_popup(*pop_parsed) == pop_text);
    CHECK(!parse_popup("finn-macos-popup\t1\t99\t5\tx\t28\n").has_value());
    CHECK(!parse_popup("finn-macos-popup\t1\t99\t5\t2147483648\t28\n"));
    CHECK(!parse_popup("finn-macos-popup\t2\t99\t5\t1\t28\t0\t8\n"));
    CHECK(!parse_popup("finn-macos-popup\t2\t99\t5\t1\t28\n"));
    pop.x = -7;
    pop.window_width = 200;
    pop.window_height = 300;
    const auto local = parse_popup(serialize_popup(pop));
    CHECK(local && local->x == -7 && local->window_width == 200 && local->window_height == 300);
    CHECK(serialize_popup(*local) == serialize_popup(pop));
    CHECK(popup_output_axis(160, 200, 550, 300, 1440) == 790);
    CHECK(popup_output_axis(-100, 200, 20, 300, 1440) == 0);
    CHECK(popup_output_axis(2147483647, 1, 200, 300, 1440) == 1440);
    const auto paction = parse_action(serialize_popup_action(99, "0"));
    CHECK(paction.has_value() && paction->popup && paction->pid == 99);

    // Shortcut display follows the Cmd->Ctrl dispatch mapping.
    CHECK(format_shortcut("") == "");
    CHECK(format_shortcut("q") == "Ctrl+Q");
    CHECK(format_shortcut("Q") == "Ctrl+Q");
    CHECK(format_shortcut("1") == "Ctrl+1");
    CHECK(format_shortcut("F5") == "Ctrl+F5");

    std::printf("test_macos_menu_bar: ok\n");
    return 0;
}
