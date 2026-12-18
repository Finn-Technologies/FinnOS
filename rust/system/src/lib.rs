//! FinnOS system telemetry, DRM/EDID display probing, Apple Silicon & Intel
//! MacBook hardware profiles, local account policy, and login wire framing.
#![forbid(unsafe_code)]

pub mod accounts;
pub mod display;
pub mod hardware;
pub mod login_protocol;
pub mod telemetry;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_meminfo_stat_loadavg_osrelease() {
        let mem = telemetry::parse_meminfo(
            "MemTotal:       16384000 kB\nMemFree:         2000000 kB\nMemAvailable:    8192000 kB\n",
        );
        assert_eq!(mem.used_kb(), 8_192_000);
        assert!((mem.used_percent().unwrap() - 50.0).abs() < 0.01);

        let a = telemetry::parse_proc_stat_cpu("cpu  100 0 50 850 0 0 0 0\n").unwrap();
        let b = telemetry::parse_proc_stat_cpu("cpu  150 0 100 950 0 0 0 0\n").unwrap();
        assert!((telemetry::CpuCounters::utilization_since(a, b).unwrap() - 50.0).abs() < 0.01);

        let load = telemetry::parse_loadavg("0.42 0.35 0.21 1/300 1234\n").unwrap();
        assert!((load.one - 0.42).abs() < 0.001);

        let os = telemetry::parse_os_release("ID=finnos\nPRETTY_NAME=\"FinnOS\"\nVERSION_ID=\"0.4\"\n");
        assert_eq!(os.id, "finnos");
        assert_eq!(os.pretty_name, "FinnOS");
    }

    #[test]
    fn classifies_apple_silicon_and_intel_macbooks() {
        let m4_air = hardware::classify_apple_silicon_compatible("apple,j713\0apple,t8132\0");
        assert!(m4_air.is_apple_silicon);
        assert_eq!(m4_air.soc, hardware::AppleSiliconSoC::M4T8132);
        assert_eq!(m4_air.board_id, "j713");
        assert!(m4_air.has_notch);
        assert_eq!(m4_air.notch_height_px, 64);
        assert_eq!(m4_air.dtb_name, "t8132-j713.dtb");
        assert_eq!(m4_air.touch_id_status, hardware::SubsystemStatus::Experimental);

        let neo = hardware::classify_apple_silicon_board("Mac17,5");
        assert!(neo.is_apple_silicon);
        assert_eq!(neo.soc, hardware::AppleSiliconSoC::A18ProT8140);
        assert_eq!(neo.marketing_name, "MacBook Neo");
        assert_eq!(neo.support_tier, hardware::AppleSiliconSupportTier::Supported);

        let rejected = hardware::classify_apple_silicon_board("other,j713");
        assert!(!rejected.is_apple_silicon);

        let mbp_t1 = hardware::classify_intel_macbook("MacBookPro14,2");
        assert!(mbp_t1.supported_intel_macbook);
        assert!(mbp_t1.has_touch_bar);
        assert_eq!(mbp_t1.touch_bar_kind, hardware::TouchBarKind::T1IBridge);
        assert_eq!(mbp_t1.audio_driver, "snd_hda_cs8409");

        let mbp_t2 = hardware::classify_intel_macbook("MacBookPro16,3");
        assert_eq!(mbp_t2.generation, hardware::MacBookGeneration::T22018_2020);
        assert_eq!(mbp_t2.bluetooth_driver, "hci_bcm4377");

        // Apple Silicon ID must not match Intel classifier.
        assert!(!hardware::classify_intel_macbook("MacBookPro17,1").supported_intel_macbook);
    }

    #[test]
    fn display_mode_parsing_and_edid() {
        let m = display::parse_mode_string("2560x1440@120").unwrap();
        assert_eq!(m.width, 2560);
        assert_eq!(m.height, 1440);
        assert_eq!(m.refresh_hz, 120);
        assert_eq!(display::format_mode(m), "2560x1440@120");
        assert_eq!(display::qt_connector_name("card0-eDP-1"), "eDP-1");
        assert!(display::parse_mode_string("bad").is_none());

        // Minimal synthetic EDID with 1920x1080@60 detailed timing descriptor.
        let mut edid = [0u8; 128];
        edid[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        let dtd = &mut edid[54..72];
        // 148.5 MHz = 14850 * 10 kHz
        dtd[0..2].copy_from_slice(&14850u16.to_le_bytes());
        // 1920 active + 280 blank = 2200 total
        dtd[2] = (1920 & 0xff) as u8;
        dtd[3] = (280 & 0xff) as u8;
        dtd[4] = (((1920 >> 8) & 0x0f) << 4 | ((280 >> 8) & 0x0f)) as u8;
        // 1080 active + 45 blank = 1125 total
        dtd[5] = (1080 & 0xff) as u8;
        dtd[6] = (45 & 0xff) as u8;
        dtd[7] = (((1080 >> 8) & 0x0f) << 4 | ((45 >> 8) & 0x0f)) as u8;
        let modes = display::parse_edid(&edid);
        assert_eq!(modes.len(), 1);
        assert_eq!(modes[0].width, 1920);
        assert_eq!(modes[0].height, 1080);
        assert_eq!(modes[0].refresh_hz, 60);
        assert!(modes[0].native);
    }

    #[test]
    fn accounts_and_login_protocol() {
        let policy = accounts::AccountPolicy::default();
        let list = accounts::parse_accounts_from_texts(
            "root:x:0:0:root:/root:/bin/bash\nalice:x:1000:1000:Alice Smith:/home/alice:/bin/bash\nbob:x:1001:1001:Bob:/home/bob:/bin/bash\n",
            Some("wheel:x:10:alice\n"),
            Some("alice:$y$hash:20000:0:99999:7:::\nbob::20000:0:99999:7:::\n"),
            Some("alice\n"),
            "alice",
            &policy,
        );
        assert_eq!(list.accounts.len(), 2);
        assert!(list.accounts[0].is_admin);
        assert!(list.accounts[0].is_primary);
        assert!(accounts::is_last_enabled_admin(&list, "alice"));
        assert!(accounts::account_offered_to_greeter(&list.accounts[0]));
        assert!(!accounts::account_offered_to_greeter(&list.accounts[1])); // passwordless
        assert_eq!(accounts::next_local_uid(&list, &policy), Some(1002));

        let hdr = login_protocol::parse_request_header("AUTH alice 12\n").unwrap();
        assert_eq!(hdr.verb, login_protocol::Verb::Auth);
        assert_eq!(hdr.username, "alice");
        assert_eq!(hdr.first_bytes, 12);
        assert!(login_protocol::parse_request_header("AUTH alice 9999\n").is_err());
        assert!(login_protocol::parse_request_header("POWER halt\n").is_err());
        assert_eq!(
            login_protocol::Reply::parse(&login_protocol::Reply::Locked.format(30)),
            (login_protocol::Reply::Locked, 30)
        );
        assert!(login_protocol::peer_is_greeter(100, 999, "Groups:\t999 42\n", 42));
        assert!(!login_protocol::peer_is_greeter(100, 999, "Groups:\t999 10\n", 42));
    }
}
