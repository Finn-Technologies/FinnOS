#!/usr/bin/env python3
"""Sync the Settings subset of FinnUI's catalogs for standalone Rust builds."""
import argparse
import json
import re
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[1] / "src/ui/i18n"
TARGET = HERE / "src/i18n/messages.rs"

# Keep the source keys identical to the FinnOS context. Only export
# Settings messages, never look up user-supplied names or device labels.
SHARED = """
Keyboard layout
Variant
Refresh
Cancel
Save
Saved
Applies to mice and touchpads.
Trackpad speed
Wheel scroll speed
Two-finger scroll speed
Tap to click
Settings
About
About this device
Wi-Fi
Bluetooth
Network
General
Appearance
Display
Sound
Language & Keyboard
Mouse & Touchpad
Users
FinnIntelligence
Power
Compatibility
Software Update
Search anything
Hostname
Memory
Unavailable
%1 available
Light
Dark
Standard
High contrast
Wallpaper
Brightness
Battery
Storage
Size of text and apps
Mouse speed
Natural scrolling
Output device
Mute
Eye Care
System language
""".strip().splitlines()

# Additional copy for interactions specific to the Rust review client.
# A future matching FinnUI translation takes precedence.
NATIVE = {
    "Cannot access pointer settings": ("Zeigereinstellungen nicht verfügbar", "İşaretçi ayarlarına erişilemiyor"),
    "Arabic": ("Arabisch", "Arapça"),
    "Canadian": ("Kanadisch", "Kanada"),
    "Chinese (Simplified)": ("Chinesisch (vereinfacht)", "Çince (Basitleştirilmiş)"),
    "Danish": ("Dänisch", "Danca"),
    "Dutch": ("Niederländisch", "Felemenkçe"),
    "English (UK)": ("Englisch (UK)", "İngilizce (BK)"),
    "English (US)": ("Englisch (USA)", "İngilizce (ABD)"),
    "English (United Kingdom)": ("Englisch (Vereinigtes Königreich)", "İngilizce (Birleşik Krallık)"),
    "English (United States)": ("Englisch (Vereinigte Staaten)", "İngilizce (Amerika Birleşik Devletleri)"),
    "Finnish": ("Finnisch", "Fince"),
    "French": ("Französisch", "Fransızca"),
    "German": ("Deutsch", "Almanca"),
    "Greek": ("Griechisch", "Yunanca"),
    "Hebrew": ("Hebräisch", "İbranice"),
    "Hindi": ("Hindi", "Hintçe"),
    "Indian": ("Indisch", "Hindistan"),
    "International (dead keys)": ("International (Tottasten)", "Uluslararası (ölü tuşlar)"),
    "Italian": ("Italienisch", "İtalyanca"),
    "Japanese": ("Japanisch", "Japonca"),
    "Korean": ("Koreanisch", "Korece"),
    "No dead keys": ("Ohne Tottasten", "Ölü tuşlar kapalı"),
    "Norwegian": ("Norwegisch", "Norveççe"),
    "Polish": ("Polnisch", "Lehçe"),
    "Portuguese": ("Portugiesisch", "Portekizce"),
    "Portuguese (Brazil)": ("Portugiesisch (Brasilien)", "Portekizce (Brezilya)"),
    "Portuguese (Portugal)": ("Portugiesisch (Portugal)", "Portekizce (Portekiz)"),
    "Russian": ("Russisch", "Rusça"),
    "Spanish": ("Spanisch", "İspanyolca"),
    "Swedish": ("Schwedisch", "İsveççe"),
    "Swiss": ("Schweizerisch", "İsviçre"),
    "Turkish": ("Türkisch", "Türkçe"),
    "Turkish F": ("Türkisch F", "Türkçe F"),
    "Ukrainian": ("Ukrainisch", "Ukraynaca"),
    "Preferred language": ("Bevorzugte Sprache", "Tercih edilen dil"),
    "Next": ("Weiter", "Sonraki"),
    "Previous": ("Zurück", "Önceki"),
    "Selected": ("Ausgewählt", "Seçili"),
    "No matches": ("Keine Treffer", "Eşleşme yok"),
    "No preference set": ("Keine Auswahl", "Tercih belirtilmedi"),
    "Choose a layout first": ("Zuerst Layout wählen", "Önce bir düzen seçin"),
    "Open full language settings": ("Alle Spracheinstellungen öffnen", "Tüm dil ayarlarını aç"),
    "Open full pointer settings": ("Alle Zeigereinstellungen öffnen", "Tüm işaretçi ayarlarını aç"),
    "Reading pointer settings…": ("Zeigereinstellungen werden gelesen…", "İşaretçi ayarları okunuyor…"),
    "Saving pointer settings…": ("Zeigereinstellungen werden gespeichert…", "İşaretçi ayarları kaydediliyor…"),
    "Pointer request interrupted": ("Zeigeranfrage unterbrochen", "İşaretçi isteği kesildi"),
    "Type to test the active keyboard": ("Aktive Tastatur hier testen", "Etkin klavyeyi burada deneyin"),
    "Checking and saving…": ("Wird geprüft und gespeichert…", "Denetleniyor ve kaydediliyor…"),
    "Reading preferences…": ("Einstellungen werden gelesen…", "Tercihler okunuyor…"),
    "Saved preferences can differ from active input.": ("Die aktive Eingabe kann von der Auswahl abweichen.", "Etkin giriş kayıtlı tercihlerden farklı olabilir."),
    "Filter by name or code": ("Nach Name oder Code filtern", "Ada veya koda göre filtrele"),
    "Applies to apps that follow your language.": ("Gilt für Apps, die deiner Sprache folgen.", "Dil tercihinizi kullanan uygulamalar için geçerlidir."),
    "A new layout starts with its standard variant.": ("Neues Layout startet mit der Standardvariante.", "Yeni düzen standart çeşidiyle başlar."),
    "Save checks the variant against the chosen layout.": ("Speichern prüft die Variante für das Layout.", "Kaydederken çeşidin düzene uygunluğu denetlenir."),
    "Preferences changed. Refresh and try again.": ("Änderung erkannt. Aktualisieren und erneut versuchen.", "Tercihler değişti. Yenileyip tekrar deneyin."),
    "Cannot list installed languages": ("Installierte Sprachen nicht abrufbar", "Yüklü diller listelenemiyor"),
    "No supported languages installed": ("Keine unterstützten Sprachen installiert", "Desteklenen dil yüklü değil"),
    "Cannot compile this layout and variant": ("Layout und Variante nicht verwendbar", "Bu düzen ve çeşit derlenemiyor"),
    "Could not verify the keymap": ("Tastenbelegung nicht überprüfbar", "Tuş eşlemesi doğrulanamadı"),
    "Cannot read language preferences": ("Spracheinstellungen nicht lesbar", "Dil tercihleri okunamıyor"),
    "Cannot read keyboard preferences": ("Tastatureinstellungen nicht lesbar", "Klavye tercihleri okunamıyor"),
    "XKB tools unavailable": ("XKB nicht verfügbar", "XKB araçları yok"),
    "Use full Settings for this layout": ("Alle Einstellungen öffnen", "Tam ayarları kullanın"),
    "No verified variants": ("Keine geprüften Varianten", "Doğrulanmış çeşit yok"),
    "Choice unavailable": ("Auswahl nicht verfügbar", "Seçenek kullanılamıyor"),
    "Language unavailable. Refresh and try again.": ("Sprache nicht verfügbar. Erneut aktualisieren.", "Dil kullanılamıyor. Yenileyip tekrar deneyin."),
    "Could not finish reading preferences": ("Einstellungen nicht vollständig gelesen", "Tercihler okunamadı"),
    "No results": ("Keine Ergebnisse", "Sonuç yok"),
    "Open full general settings": ("Alle allgemeinen Einstellungen öffnen", "Tüm genel ayarları aç"),
    "Open full appearance settings": ("Alle Darstellungseinstellungen öffnen", "Tüm görünüm ayarlarını aç"),
    "Color scheme": ("Farbschema", "Renk düzeni"),
    "Motion": ("Bewegung", "Hareket"),
    "Reduced": ("Reduziert", "Azaltılmış"),
    "Accent color": ("Akzentfarbe", "Vurgu rengi"),
    "Schedules…": ("Zeitpläne…", "Zamanlamalar…"),
    "Eye Care and Dark Mode…": ("Augenschonen und Dunkelmodus…", "Göz konforu ve koyu mod…"),
    "%1 free": ("%1 frei", "%1 boş"),
    "Saving appearance…": ("Darstellung wird gespeichert…", "Görünüm kaydediliyor…"),
    "Opening Settings…": ("Einstellungen werden geöffnet…", "Ayarlar açılıyor…"),
    "Opening FinnIntelligence…": ("FinnIntelligence wird geöffnet…", "FinnIntelligence açılıyor…"),
}


def generate():
    catalogs = [json.loads((SOURCE / f"{lang}.json").read_text(encoding="utf-8"))
                for lang in ("de", "tr")]
    if set(SHARED) & NATIVE.keys() or len(set(SHARED)) != len(SHARED):
        raise ValueError("Duplicate Settings key")
    rows = [
        "// Generated by rust/native-settings/translations.py from FinnUI and native copy.",
        "#[rustfmt::skip]",
        "pub(super) const LABELS: &[(&str, &str, &str)] = &[",
    ]
    for key in sorted(SHARED + list(NATIVE)):
        row = [key]
        for i, catalog in enumerate(catalogs):
            value = catalog[key] if key in catalog else NATIVE[key][i]
            if not value.strip() or not value.isprintable():
                raise ValueError(f"Invalid translation for {key!r}")
            if sorted(re.findall(r"%\d+", value)) != sorted(re.findall(r"%\d+", key)):
                raise ValueError(f"Placeholder mismatch for {key!r}")
            row.append(value)
        quoted = ", ".join(json.dumps(s, ensure_ascii=False) for s in row)
        rows.append(f"    ({quoted}),")
    return "\n".join(rows + ["];", ""])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = generate()
    if args.check:
        if TARGET.read_text(encoding="utf-8") != output:
            raise SystemExit("Refresh the catalog with python3 rust/native-settings/translations.py")
    else:
        TARGET.parent.mkdir(exist_ok=True)
        TARGET.write_text(output, encoding="utf-8")
    print(f"Checked {len(SHARED) + len(NATIVE)} Settings messages in German and Turkish")
