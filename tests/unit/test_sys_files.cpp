#include "system/guest_tools.hpp"
#include "system/sys_files.hpp"

#include <cstdio>
#include <filesystem>
#include <fstream>
#include <string>
#include <sys/stat.h>
#include <unistd.h>

namespace {

#define CHECK(condition)                                                   \
    do {                                                                   \
        if (!(condition)) {                                                \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,    \
                         __LINE__, #condition);                            \
            return false;                                                  \
        }                                                                  \
    } while (false)

class TempDir {
public:
    TempDir() {
        path_ = std::filesystem::temp_directory_path() /
                ("finn-sys-test-" + std::to_string(::getpid()));
        std::error_code ignored;
        std::filesystem::remove_all(path_, ignored);
        std::filesystem::create_directories(path_);
    }
    ~TempDir() {
        std::error_code ignored;
        std::filesystem::remove_all(path_, ignored);
    }
    std::string dir_str() const { return path_.string(); }
    void write(std::string_view rel, std::string_view content) const {
        const auto file = path_ / std::string(rel);
        std::filesystem::create_directories(file.parent_path());
        std::ofstream out(file);
        out << content;
    }

private:
    std::filesystem::path path_;
};

bool test_locale_preference() {
    TempDir tmp;
    tmp.write("locale.conf", "# Locale\nLC_ALL=ignored\nLANG=/invalid\nLANG=\"tr_TR.UTF-8\"\n");
    CHECK(finn::sys::read_locale_preference(tmp.dir_str() + "/locale.conf") == "tr_TR.UTF-8");
    CHECK(finn::sys::read_locale_preference(tmp.dir_str() + "/missing").empty());
    return true;
}

bool test_settings_roundtrip() {
    const std::string raw =
        "dark=1\n"
        "dim_wallpaper_in_dark_mode=0\n"
        "accent=#4F46E5\n"
        "avatar_color=mint\n"
        "form_factor=tv\n"
        "alert_sound=Chime\n"
        "alert_volume=60\n"
        "startup_sound=0\n"
        "ui_sounds=1\n"
        "volume_feedback=0\n"
        "pointer_speed=1.6\ntrackpad_speed=0.65\nfinger_speed=1.4\n"
        "scroll_speed=0.75\n"
        "tap_to_click=0\neye_care=1\neye_schedule=1\neye_start=1280\neye_end=360\n"
        "dark_schedule=1\ndark_start=1300\ndark_end=400\n"
        "natural_scroll=1\n"
        "dock_pins=settings,files,terminal\n"
        "reduced_motion=1\n"
        "scale=1.25\n"
        "resolution=1920x1080\n"
        "refresh_rate=60\n";
    const auto s = finn::sys::parse_settings(raw);
    CHECK(finn::sys::parse_settings("dark=1\n").dim_wallpaper_in_dark_mode);
    CHECK(s.dark);
    CHECK(!s.dim_wallpaper_in_dark_mode);
    CHECK(s.accent == "#4F46E5");
    CHECK(s.avatar_color == "mint");
    CHECK(s.form_factor == "tv");
    CHECK(s.alert_sound == "Chime");
    CHECK(s.alert_volume == 60);
    CHECK(!s.startup_sound);
    CHECK(s.ui_sounds);
    CHECK(!s.volume_feedback);
    CHECK(s.pointer_speed == 1.6);
    CHECK(s.scroll_speed == 0.75);
    CHECK(s.natural_scroll);
    CHECK(s.reduced_motion);
    CHECK(s.scale == 1.25);
    CHECK(s.resolution == "1920x1080");
    CHECK(s.refresh_rate_hz == 60);
    CHECK(s.dock_pins.size() == 3);
    const auto s2 = finn::sys::parse_settings(finn::sys::serialize_settings(s));
    CHECK(s2.dark);
    CHECK(!s2.dim_wallpaper_in_dark_mode);
    CHECK(s2.avatar_color == "mint");
    CHECK(s2.form_factor == "tv");
    CHECK(s2.alert_sound == "Chime");
    CHECK(s2.alert_volume == 60);
    CHECK(!s2.startup_sound);
    CHECK(s2.pointer_speed == 1.6);
    CHECK(s2.trackpad_speed == 0.65);
    CHECK(s2.finger_speed == 1.4);
    CHECK(finn::sys::parse_settings("trackpad_speed=0\nfinger_speed=nan\n").trackpad_speed == 0.85);
    CHECK(s2.scroll_speed == 0.75);
    CHECK(s2.natural_scroll);
    CHECK(!s2.tap_to_click && s2.eye_care && s2.eye_schedule);
    CHECK(s2.eye_start == 1280 && s2.eye_end == 360);
    CHECK(s2.dark_schedule && s2.dark_start == 1300 && s2.dark_end == 400);
    CHECK(finn::sys::parse_settings("eye_start=1440\n").eye_start == 1200);
    using finn::sys::in_daily_window;
    CHECK(in_daily_window(1280, 1280, 360));
    CHECK(in_daily_window(0, 1280, 360));
    CHECK(!in_daily_window(360, 1280, 360));
    CHECK(in_daily_window(400, 360, 480));
    CHECK(!in_daily_window(400, 400, 400));
    CHECK(s2.reduced_motion);
    CHECK(s2.scale == 1.25);
    CHECK(s2.resolution == "1920x1080");
    CHECK(s2.refresh_rate_hz == 60);
    // Out-of-range pointer settings keep the defaults rather than escaping
    // the range the compositor and sliders expect.
    const auto clamped =
        finn::sys::parse_settings("pointer_speed=9\nscroll_speed=0.1\nnatural_scroll=1\n");
    CHECK(clamped.pointer_speed == 1.0);
    CHECK(clamped.scroll_speed == 1.0);
    CHECK(clamped.natural_scroll);
    CHECK(finn::sys::parse_settings("").natural_scroll);
    CHECK(!finn::sys::parse_settings("natural_scroll=0\n").natural_scroll);
    CHECK(finn::sys::parse_settings("dark=1\n").pointer_speed == 1.0);
    return true;
}

bool test_math_eval() {
    CHECK(finn::sys::evaluate_math_expression("2 + 3 * 4") == "14");
    CHECK(finn::sys::evaluate_math_expression("(10 + 2) / 3") == "4");
    CHECK(finn::sys::evaluate_math_expression("1 / 0").empty());
    CHECK(finn::sys::evaluate_math_expression("hello world").empty());
    return true;
}

bool test_honest_sysfs_readers() {
    const TempDir empty_sys;
    CHECK(!finn::sys::read_backlight(empty_sys.dir_str()).available);
    const auto empty_bat = finn::sys::read_battery(empty_sys.dir_str());
    CHECK(!empty_bat.available);
    CHECK(empty_bat.ac_online);
    CHECK(empty_bat.status_text == "Plugged in");

    const TempDir real_sys;
    const auto leds = real_sys.dir_str() + "/leds";
    CHECK(!finn::sys::write_keyboard_light(20, leds));
    CHECK(!finn::sys::sync_caps_lock(true, leds));
    real_sys.write("leds/input3::numlock/brightness", "1");
    real_sys.write("leds/input3::capslock/brightness", "0");
    real_sys.write("leds/input6::capslock/brightness", "0");
    real_sys.write("leds/input6::capslock/max_brightness", "1");
    CHECK(!finn::sys::read_keyboard_light(leds).available);
    real_sys.write("leds/spi:white:kbd_backlight/max_brightness", "255\n");
    real_sys.write("leds/spi:white:kbd_backlight/brightness", "999");
    CHECK(!finn::sys::read_keyboard_light(leds).available);
    real_sys.write("leds/spi:white:kbd_backlight/brightness", "0\n");
    CHECK(finn::sys::write_keyboard_light(50, leds));
    CHECK(finn::sys::read_keyboard_light(leds).brightness == 128);
    CHECK(finn::sys::sync_caps_lock(true, leds));
    CHECK(std::ifstream(leds + "/input3::capslock/brightness").get() == '1');
    CHECK(std::ifstream(leds + "/input6::capslock/brightness").get() == '1');
    CHECK(finn::sys::sync_caps_lock(false, leds));
    CHECK(std::ifstream(leds + "/input3::capslock/brightness").get() == '0');
    CHECK(std::ifstream(leds + "/input3::numlock/brightness").get() == '1');
    CHECK(finn::sys::read_keyboard_light(leds).brightness == 128);
    CHECK(finn::sys::write_keyboard_light(0, leds));
    CHECK(finn::sys::read_keyboard_light(leds).brightness == 0);
    CHECK(finn::sys::write_keyboard_light(125, leds));
    CHECK(finn::sys::read_keyboard_light(leds).brightness == 255);
    for (const auto* name : {"white:kbd_backlight", "apple::kbd_backlight"}) {
        const auto path = std::string("leds/") + name;
        real_sys.write(path + "/max_brightness", "127");
        real_sys.write(path + "/brightness", "32");
        CHECK(finn::sys::read_keyboard_light(leds).device == name);
        real_sys.write(path + "/brightness", "invalid");
    }
    real_sys.write("leds/kbd_backlight/max_brightness", "127");
    real_sys.write("leds/kbd_backlight/brightness", "0");
    CHECK(finn::sys::read_keyboard_light(leds).device == "kbd_backlight");
    CHECK(finn::sys::write_keyboard_light(50, leds));
    CHECK(finn::sys::read_keyboard_light(leds).brightness == 64);
    std::string external;
    std::ifstream(leds + "/spi:white:kbd_backlight/brightness") >> external;
    CHECK(external == "255");

    // Firmware backlight vs raw GPU backlight: read_backlight must prefer raw.
    real_sys.write("acpi_video0/brightness", "5\n");
    real_sys.write("acpi_video0/max_brightness", "10\n");
    real_sys.write("acpi_video0/type", "firmware\n");
    real_sys.write("intel_backlight/actual_brightness", "400\n");
    real_sys.write("intel_backlight/brightness", "400\n");
    real_sys.write("intel_backlight/max_brightness", "800\n");
    real_sys.write("intel_backlight/type", "raw\n");
    const auto bl = finn::sys::read_backlight(real_sys.dir_str());
    CHECK(bl.available);
    CHECK(bl.device == "intel_backlight");
    CHECK(bl.percent == 50);
    real_sys.write("apple-panel-bl/brightness", "50");
    real_sys.write("apple-panel-bl/max_brightness", "100");
    CHECK(finn::sys::read_backlight(real_sys.dir_str()).device == "apple-panel-bl");
    CHECK(finn::sys::write_backlight_percent(0, real_sys.dir_str()));
    CHECK(finn::sys::read_backlight(real_sys.dir_str()).brightness == 1);

    real_sys.write("BAT0/type", "Battery\n");
    real_sys.write("BAT0/capacity", "84\n");
    real_sys.write("BAT0/status", "Discharging\n");
    const auto bat = finn::sys::read_battery(real_sys.dir_str());
    CHECK(bat.available);
    CHECK(bat.capacity_percent == 84);
    CHECK(!bat.charging);
    CHECK(bat.discharging);
    CHECK(bat.state == "Discharging");
    return true;
}

bool test_proc_parsers() {
    const auto mem = finn::sys::parse_meminfo(
        "MemTotal:        8000000 kB\n"
        "MemFree:         2000000 kB\n"
        "MemAvailable:    5000000 kB\n");
    CHECK(mem.total_kib == 8000000ULL);
    CHECK(mem.available_kib == 5000000ULL);
    CHECK(mem.used_kib == 3000000ULL);

    const auto cpus = finn::sys::parse_proc_stat(
        "cpu  100 10 40 850 0 0 0 0 0 0\n"
        "cpu0 50 5 20 425 0 0 0 0 0 0\n");
    CHECK(cpus.size() == 2);
    CHECK(cpus[0].name == "cpu");
    CHECK(cpus[0].total == 1000ULL);
    CHECK(cpus[0].idle == 850ULL);
    return true;
}

bool test_guest_tools_probe() {
    // 1. Bare-metal environment: no hypervisor, no guest binaries, no modules.
    {
        const TempDir bare;
        bare.write("dmi/sys_vendor", "LENOVO\n");
        bare.write("dmi/product_name", "ThinkPad\n");
        bare.write("proc/cpuinfo", "flags\t: fpu vme de pse tsc\n");
        bare.write("proc/mounts", "/dev/sda2 / ext4 rw 0 0\n");
        finn::sys::GuestToolsProbePaths p;
        p.dmi_dir = bare.dir_str() + "/dmi";
        p.pci_dir = bare.dir_str() + "/pci";
        p.modules_dir = bare.dir_str() + "/modules";
        p.cpuinfo_path = bare.dir_str() + "/proc/cpuinfo";
        p.mounts_path = bare.dir_str() + "/proc/mounts";
        p.bin_dirs = {bare.dir_str() + "/bin"};
        p.media_dirs = {bare.dir_str() + "/media"};
        p.skip_systemctl = true;
        const auto env = finn::sys::probe_guest_environment(p);
        CHECK(env.hypervisor == finn::sys::HypervisorKind::kNone);
        CHECK(env.hypervisor_id == "none");
        CHECK(!env.vmware.installed);
        CHECK(!env.virtualbox.installed);
        CHECK(!env.qemu.installed);
    }

    // 2. VMware guest with open-vm-tools active, vmwgfx loaded, and HGFS mounted.
    {
        const TempDir vmw;
        vmw.write("dmi/sys_vendor", "VMware, Inc.\n");
        vmw.write("dmi/product_name", "VMware Virtual Platform\n");
        vmw.write("pci/0000:00:0f.0/vendor", "0x15ad\n");
        vmw.write("modules/vmwgfx/initstate", "live\n");
        vmw.write("modules/vmw_balloon/initstate", "live\n");
        vmw.write("proc/cpuinfo", "flags\t: fpu sse4_2 hypervisor\n");
        vmw.write("proc/mounts", "vmhgfs-fuse /mnt/hgfs fuse.vmhgfs-fuse rw 0 0\n");
        vmw.write("bin/vmtoolsd", "#!/bin/sh\n");
        ::chmod((vmw.dir_str() + "/bin/vmtoolsd").c_str(), 0755);
        finn::sys::GuestToolsProbePaths p;
        p.dmi_dir = vmw.dir_str() + "/dmi";
        p.pci_dir = vmw.dir_str() + "/pci";
        p.modules_dir = vmw.dir_str() + "/modules";
        p.cpuinfo_path = vmw.dir_str() + "/proc/cpuinfo";
        p.mounts_path = vmw.dir_str() + "/proc/mounts";
        p.bin_dirs = {vmw.dir_str() + "/bin"};
        p.media_dirs = {vmw.dir_str() + "/media"};
        p.skip_systemctl = true;
        p.active_services_override = {"vmtoolsd.service"};
        const auto env = finn::sys::probe_guest_environment(p);
        CHECK(env.hypervisor == finn::sys::HypervisorKind::kVMware);
        CHECK(env.vmware.installed);
        CHECK(env.vmware.service_active);
        CHECK(env.vmware.kernel_driver_loaded);
        CHECK(env.vmware.shared_folders_ready);
        CHECK(env.vmware.shared_folders_path == "/mnt/hgfs");
    }

    // 3. VirtualBox guest with mounted Guest Additions CD-ROM and vboxguest loaded.
    {
        const TempDir vb;
        vb.write("dmi/sys_vendor", "innotek GmbH\n");
        vb.write("dmi/product_name", "VirtualBox\n");
        vb.write("pci/0000:00:02.0/vendor", "0x80ee\n");
        vb.write("modules/vboxguest/initstate", "live\n");
        vb.write("media/VBox_GAs_7.2/VBoxLinuxAdditions.run", "#!/bin/sh\n");
        vb.write("proc/mounts", "share /media/sf_share vboxsf rw 0 0\n");
        vb.write("bin/VBoxService", "#!/bin/sh\n");
        ::chmod((vb.dir_str() + "/bin/VBoxService").c_str(), 0755);
        finn::sys::GuestToolsProbePaths p;
        p.dmi_dir = vb.dir_str() + "/dmi";
        p.pci_dir = vb.dir_str() + "/pci";
        p.modules_dir = vb.dir_str() + "/modules";
        p.cpuinfo_path = vb.dir_str() + "/proc/cpuinfo";
        p.mounts_path = vb.dir_str() + "/proc/mounts";
        p.bin_dirs = {vb.dir_str() + "/bin"};
        p.media_dirs = {vb.dir_str() + "/media"};
        p.skip_systemctl = true;
        p.active_services_override = {"vboxservice.service"};
        const auto env = finn::sys::probe_guest_environment(p);
        CHECK(env.hypervisor == finn::sys::HypervisorKind::kVirtualBox);
        CHECK(env.virtualbox.installed);
        CHECK(env.virtualbox.service_active);
        CHECK(env.virtualbox.kernel_driver_loaded);
        CHECK(env.virtualbox.shared_folders_ready);
        CHECK(!env.virtualbox.detected_cd_path.empty());
    }
    return true;
}

}  // namespace

int main() {
    if (!test_locale_preference()) return 1;
    bool ok = true;
    ok &= test_settings_roundtrip();
    ok &= test_math_eval();
    ok &= test_honest_sysfs_readers();
    ok &= test_proc_parsers();
    ok &= test_guest_tools_probe();
    if (!ok) return 1;
    std::puts("test_sys_files: ok");
    return 0;
}
