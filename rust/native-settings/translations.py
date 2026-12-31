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
Intel Graphics
NVIDIA Graphics
Model unavailable
Accent color set to %1
Apple Wi-Fi
Copy report
Chip
Wi-Fi driver
firmware missing
firmware present
no driver
No Apple Broadcom Wi-Fi card was found.
Cut
Copy
Edit
IPv4 address
Subnet mask
DNS servers
Enter a valid IPv4 address.
Enter a valid gateway.
Enter valid DNS servers.
Enter valid search domains.
Set DNS to Automatic before disabling IPv4.
Saved networks
Forget…
Forget
Forget this network
NetworkManager deletes the saved profile.
Scan
Saved network
No saved networks
Connects automatically
Priority
Metered network
Metered
Not metered
MAC address
Random
Stable
Hardware
Hidden network
Low
Normal
High
Could not read the saved network.
Details
Network Details
VPN
WireGuard
WireGuard file
No VPN profiles
Active
Automatic
Disabled
Ethernet
Not reported
IPv4
DNS
Search domains
IPv6
Connect automatically
Proxy
Applies to new sessions.
Manual
HTTP proxy
HTTPS proxy
Bypass for
Apply
Applying…
Enter the HTTP proxy.
The proxy helper is missing.
Security
Never
Auto-lock after inactivity
Lock screen wallpaper
Saving…
Add
Pictures
Downloads
Your Photos
Up
Import
Choose Wallpaper Photo
Default
Daily, local time (24-hour)
Schedule Eye Care
Schedule Dark Mode
Choosing a mode manually turns off its schedule.
Profile
Open
FinnIntelligence unavailable
Desktop
Lock Screen
FinnOS Default
Dim wallpaper in Dark Mode
The wallpaper follows the appearance of the system.
Current
Alert sound
Alert volume
Play sound on startup
Play UI sound effects
Play feedback when volume is changed
Output volume
Internal speakers unavailable
Speaker protection could not be verified. Try headphones or USB audio.
Muted
Change
Installed
Ready
Connected
Connect
Disconnect
Offline
AC Power
Power source
Plugged in
Battery level
Status
Unknown
Charging
Discharging
Full
Could not read the account list
You
On
Off
Wi-Fi adapter
Devices
Paired
Brightness unavailable
Done
Back
Keyboard brightness
Keyboard layout
Layout test
Type to test
Test keyboard layout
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
Turn off to require a physical press on the trackpad.
Settings
About
About this device
System
Kernel
Uptime
Wi-Fi
Bluetooth
Network
General
Appearance
Display
Resolution
Refresh rate
Workspace  %1 × %2
Display mode
Display mode saved.
Display scale set to %1%
Native
No display modes available
Restart FinnOS to use %1.
Previous page
Next page
Sound
Language & Keyboard
Language set to %1
Mouse & Touchpad
Users
Accounts
Filter accounts
No other accounts yet
Username
FinnIntelligence
Power
Compatibility
Software Update
Search anything
Device name
Hostname
Could not change the hostname.
Hostname changed. Sign in again to see it everywhere.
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
Content moves in the same direction as your fingers.
Output device
Mute
Eye Care
Give the screen a warmer tint.
System language
""".strip().splitlines()

# Additional copy for interactions specific to the Rust review client.
# A future matching FinnUI translation takes precedence.
NATIVE = {
    "Copy requested": ("Kopieren angefordert", "Kopyalama istendi"),
    "1 logical CPU": ("1 logische CPU", "1 mantıksal işlemci"),
    "%1 logical CPUs": ("%1 logische CPUs", "%1 mantıksal işlemci"),
    "Copy details": ("Details kopieren", "Ayrıntıları kopyala"),
    # Search captions use these product names in all three languages.
    "Handshake": ("Handshake", "Handshake"),
    "Quick Share": ("Quick Share", "Quick Share"),
    "AirDrop": ("AirDrop", "AirDrop"),
    "LocalSend": ("LocalSend", "LocalSend"),
    "Nearby sharing": ("Freigabe in der Nähe", "Yakın paylaşım"),
    "Ask before receiving files.": ("Vor dem Empfang von Dateien fragen.", "Dosyaları almadan önce sor."),
    "Paired devices can send without asking.": ("Gekoppelte Geräte können ohne Nachfrage senden.", "Eşlenmiş aygıtlar sormadan gönderebilir."),
    "All files can be accepted automatically.": ("Alle Dateien können automatisch angenommen werden.", "Tüm dosyalar otomatik olarak kabul edilebilir."),
    "Check receive rules in Handshake.": ("Prüfe die Empfangsregeln in Handshake.", "Handshake’te alma kurallarını kontrol edin."),
    "Review sharing change": ("Freigabeänderung prüfen", "Paylaşım değişikliğini incele"),
    "Your receive rules will still apply.": ("Deine Empfangsregeln gelten weiterhin.", "Alma kurallarınız geçerli kalacak."),
    "Visibility on the lock screen is enabled.": ("Sichtbarkeit auf dem Sperrbildschirm ist aktiv.", "Kilit ekranında görünürlük açık."),
    "Nearby sharing is off.": ("Freigabe in der Nähe ist aus.", "Yakın paylaşım kapalı."),
    "Sharing settings changed. Refresh to check.": ("Freigabe geändert. Bitte aktualisieren.", "Paylaşım ayarları değişti. Yenileyin."),
    "Sharing change unconfirmed. Refresh to check.": ("Freigabeänderung unbestätigt. Bitte aktualisieren.", "Paylaşım değişikliği doğrulanmadı. Yenileyin."),
    "Sharing methods": ("Freigabemethoden", "Paylaşım yöntemleri"),
    "Share files": ("Dateien teilen", "Dosya paylaş"),
    "Show pairing code": ("Kopplungscode anzeigen", "Eşleştirme kodunu göster"),
    "Enter pairing code": ("Kopplungscode eingeben", "Eşleştirme kodunu gir"),
    "Open AirPlay": ("AirPlay öffnen", "AirPlay’i aç"),
    "Share app unavailable": ("Teilen-App nicht verfügbar", "Paylaşım uygulaması yok"),
    "Could not open Handshake": ("Handshake nicht geöffnet", "Handshake açılamadı"),
    "Actions": ("Aktionen", "İşlemler"),
    "Methods": ("Methoden", "Yöntemler"),
    "Download folder": ("Download-Ordner", "İndirme klasörü"),
    "Handshake settings are unavailable.": ("Handshake-Einstellungen nicht verfügbar.", "Handshake ayarları kullanılamıyor."),
    "Operating system": ("Betriebssystem", "İşletim sistemi"),
    "Load average": ("Durchschnittliche Systemlast", "Ortalama sistem yükü"),
    "%1 h %2 min": ("%1 Std. %2 Min.", "%1 sa. %2 dk."),
    "%1 d %2 h %3 min": ("%1 T. %2 Std. %3 Min.", "%1 gün %2 sa. %3 dk."),
    "Privacy": ("Datenschutz", "Gizlilik"),
    "Active IPv4 address": ("Aktive IPv4-Adresse", "Etkin IPv4 adresi"),
    "Active IPv4 addresses": ("Aktive IPv4-Adressen", "Etkin IPv4 adresleri"),
    "Active interface": ("Aktive Schnittstelle", "Etkin arayüz"),
    "Active interfaces": ("Aktive Schnittstellen", "Etkin arayüzler"),
    "Cannot read Apple Wi-Fi details": ("Apple-WLAN-Details nicht lesbar", "Apple Wi-Fi ayrıntıları okunamadı"),
    "Expected driver": ("Erwarteter Treiber", "Beklenen sürücü"),
    "Firmware files": ("Firmware-Dateien", "Bellenim dosyaları"),
    "Requires broadcom-wl": ("Benötigt broadcom-wl", "broadcom-wl gerekiyor"),
    "Use Ethernet or a USB Wi-Fi adapter.": ("Ethernet oder einen USB-WLAN-Adapter verwenden.", "Ethernet veya USB Wi-Fi adaptörü kullanın."),
    "Paste": ("Einfügen", "Yapıştır"),
    "Select All": ("Alles auswählen", "Tümünü Seç"),
    "Avatar color": ("Avatarfarbe", "Avatar rengi"),
    "Indigo": ("Indigo", "Çivit mavisi"),
    "Mint": ("Mintgrün", "Nane yeşili"),
    "Amber": ("Bernstein", "Kehribar"),
    "Coral": ("Koralle", "Mercan"),
    "Teal": ("Petrol", "Deniz yeşili"),
    "Slate": ("Schiefergrau", "Arduvaz"),
    "Wi-Fi devices": ("WLAN-Geräte", "Wi-Fi aygıtları"),
    "Back to saved network": ("Zurück zum gespeicherten Netzwerk", "Kayıtlı ağa dön"),
    "Another connection is active": ("Andere Verbindung aktiv", "Başka bir bağlantı etkin"),
    "Available": ("Verfügbar", "Kullanılabilir"),
    "Checking Wi-Fi connection…": ("WLAN-Verbindung wird geprüft…", "Wi-Fi bağlantısı kontrol ediliyor…"),
    "Wi-Fi interfaces": ("WLAN-Schnittstellen", "Wi-Fi arayüzleri"),
    "Wi-Fi management": ("WLAN-Verwaltung", "Wi-Fi yönetimi"),
    "Back to Network Details": ("Zurück zu Netzwerk-Details", "Ağ ayrıntılarına dön"),
    "Sign in to the network": ("Im Netzwerk anmelden", "Ağda oturum aç"),
    "Browser unavailable": ("Browser nicht verfügbar", "Tarayıcı kullanılamıyor"),
    "Opening sign-in page…": ("Anmeldeseite wird geöffnet…", "Oturum açma sayfası açılıyor…"),
    "Sign-in status changed. Refresh to check.": ("Anmeldestatus geändert. Bitte aktualisieren.", "Oturum durumu değişti. Kontrol için yenileyin."),
    "Could not open the sign-in page.": ("Anmeldeseite konnte nicht geöffnet werden.", "Oturum açma sayfası açılamadı."),
    "Stop managing this interface?": ("Verwaltung beenden?", "Arayüz yönetimi durdurulsun mu?"),
    "Manage this interface?": ("Schnittstelle verwalten?", "Bu arayüz yönetilsin mi?"),
    "Manage": ("Verwalten", "Yönet"),
    "Stop managing": ("Nicht verwalten", "Yönetimi durdur"),
    "Changing Wi-Fi management…": ("WLAN-Verwaltung wird geändert…", "Wi-Fi yönetimi değiştiriliyor…"),
    "NetworkManager will stop scanning and connecting on this interface. Its current connection may drop.": ("NetworkManager sucht und verbindet sich über diese Schnittstelle nicht mehr. Die aktuelle Verbindung kann abbrechen.", "NetworkManager bu arayüzde ağ aramayı ve bağlantı kurmayı durduracak. Mevcut bağlantı kesilebilir."),
    "NetworkManager may scan and connect to a saved network automatically.": ("NetworkManager kann automatisch nach Netzen suchen und eine gespeicherte Verbindung herstellen.", "NetworkManager ağ arayabilir ve kayıtlı bir ağa otomatik olarak bağlanabilir."),
    "Could not change Wi-Fi management. Refresh to check.": ("WLAN-Verwaltung nicht geändert. Bitte aktualisieren.", "Wi-Fi yönetimi değiştirilemedi. Kontrol için yenileyin."),
    "Wi-Fi management unconfirmed. Refresh to check.": ("WLAN-Verwaltung unbestätigt. Bitte aktualisieren.", "Wi-Fi yönetimi doğrulanmadı. Kontrol için yenileyin."),
    "Could not change the Wi-Fi connection.": ("WLAN-Verbindung konnte nicht geändert werden.", "Wi-Fi bağlantısı değiştirilemedi."),
    "Current hostname": ("Aktueller Hostname", "Geçerli makine adı"),
    "Static hostname": ("Statischer Hostname", "Sabit makine adı"),
    "Not set": ("Nicht festgelegt", "Ayarlanmadı"),
    "The hostname service is unavailable.": ("Der Hostname-Dienst ist nicht verfügbar.", "Makine adı hizmeti kullanılamıyor."),
    "Use 1–63 letters or digits with hyphens only between them.": ("1–63 Buchstaben oder Ziffern mit Bindestrichen dazwischen.", "Aralarında tire olabilen 1–63 harf veya rakam girin."),
    "The saved hostname changed. Refresh to check.": ("Gespeicherter Hostname geändert. Zum Prüfen aktualisieren.", "Kayıtlı makine adı değişti. Kontrol etmek için yenileyin."),
    "Use full Settings for this hostname.": ("Diesen Namen in den vollständigen Einstellungen ändern.", "Bu makine adı için tam Ayarlar’ı kullanın."),
    "Sets the saved name for this computer.": ("Legt den gespeicherten Namen für diesen Computer fest.", "Bu bilgisayarın kayıtlı adını belirler."),
    "Use full Settings if administrator approval is needed.": ("Bei erforderlicher Adminfreigabe die vollständigen Einstellungen öffnen.", "Yönetici onayı gerekiyorsa tam Ayarlar’ı kullanın."),
    "Blue": ("Blau", "Mavi"),
    "Purple": ("Lila", "Mor"),
    "Pink": ("Pink", "Pembe"),
    "Red": ("Rot", "Kırmızı"),
    "Orange": ("Orange", "Turuncu"),
    "Yellow": ("Gelb", "Sarı"),
    "Green": ("Grün", "Yeşil"),
    "Graphite": ("Graphit", "Grafit"),
    "Back to Wi-Fi": ("Zurück zu WLAN", "Wi-Fi ayarlarına dön"),
    "Back to Network": ("Zurück zu Netzwerk", "Ağ ayarlarına dön"),
    "Back to saved networks": ("Zurück zu gespeicherten Netzwerken", "Kayıtlı ağlara dön"),
    "Infrastructure": ("Infrastruktur", "Altyapı"),
    "Access point": ("Zugangspunkt", "Erişim noktası"),
    "Ad hoc": ("Ad-hoc", "Ad hoc"),
    "Mesh": ("Mesh", "Örgü ağ"),
    "Stable per SSID": ("Pro SSID stabil", "Her SSID için sabit"),
    "SSID": ("SSID", "SSID"),
    "Reading saved networks…": ("Gespeicherte Netzwerke werden gelesen…", "Kayıtlı ağlar okunuyor…"),
    "Reading profile…": ("Profil wird gelesen…", "Profil okunuyor…"),
    "Forgetting network…": ("Netzwerk wird entfernt…", "Ağ unutuluyor…"),
    "Joining again may require a password.": ("Für eine erneute Verbindung kann ein Passwort nötig sein.", "Tekrar bağlanmak için parola gerekebilir."),
    "Profile name or SSID too long to review.": ("Profilname oder SSID zu lang für die Prüfung.", "Profil adı veya SSID inceleme için çok uzun."),
    "Only inactive, writable Wi-Fi profiles can be forgotten.": ("Nur inaktive, änderbare WLAN-Profile lassen sich entfernen.", "Yalnızca etkin olmayan ve yazılabilir Wi-Fi profilleri unutulabilir."),
    "Could not forget this network.": ("Dieses Netzwerk konnte nicht entfernt werden.", "Bu ağ unutulamadı."),
    "Removal unconfirmed. Refresh the saved networks.": ("Entfernen unbestätigt. Gespeicherte Netzwerke aktualisieren.", "Silme doğrulanmadı. Kayıtlı ağları yenileyin."),
    "Keep current address": ("Aktuelle Adresse beibehalten", "Geçerli adresi koru"),
    "Key management": ("Schlüsselverwaltung", "Anahtar yönetimi"),
    "No active Ethernet or Wi-Fi connection": ("Keine aktive Ethernet- oder WLAN-Verbindung", "Etkin Ethernet veya Wi-Fi bağlantısı yok"),
    "Reading connection details…": ("Verbindungsdetails werden gelesen…", "Bağlantı ayrıntıları okunuyor…"),
    "Reading VPN profiles…": ("VPN-Profile werden gelesen…", "VPN profilleri okunuyor…"),
    "Cannot read VPN profiles.": ("VPN-Profile nicht lesbar.", "VPN profilleri okunamadı."),
    "Checking VPN connection…": ("VPN-Verbindung wird geprüft…", "VPN bağlantısı kontrol ediliyor…"),
    "Connecting…": ("Verbinden…", "Bağlanıyor…"),
    "Connection failed": ("Verbindung fehlgeschlagen", "Bağlantı başarısız"),
    "Disconnecting…": ("Trennen…", "Bağlantı kesiliyor…"),
    "Could not change the VPN connection.": ("VPN-Verbindung konnte nicht geändert werden.", "VPN bağlantısı değiştirilemedi."),
    "Invalid VPN response": ("Ungültige VPN-Antwort", "Geçersiz VPN yanıtı"),
    "Import…": ("Importieren…", "İçe aktar…"),
    "Back to VPN": ("Zurück zu VPN", "VPN’e dön"),
    "Review": ("Prüfen", "Gözden geçir"),
    "Edit path": ("Pfad ändern", "Yolu düzenle"),
    "Profile name": ("Profilname", "Profil adı"),
    "Enter a file path. Do not paste keys or file contents.": ("Nur den Pfad eingeben. Keine Schlüssel oder Dateiinhalte einfügen.", "Yalnızca dosya yolunu girin. Anahtar veya dosya içeriği yapıştırmayın."),
    "Only import files you trust.": ("Nur vertraute Dateien importieren.", "Yalnızca güvendiğiniz dosyaları içe aktarın."),
    "NetworkManager may save the profile for all users.": ("NetworkManager kann das Profil für alle Benutzer speichern.", "NetworkManager profili tüm kullanıcılar için kaydedebilir."),
    "It may connect automatically and change network routes.": ("Es kann sich automatisch verbinden und Netzwerkrouten ändern.", "Otomatik bağlanabilir ve ağ yollarını değiştirebilir."),
    "Checking file and profile name…": ("Datei und Profilname werden geprüft…", "Dosya ve profil adı denetleniyor…"),
    "Importing profile…": ("Profil wird importiert…", "Profil içe aktarılıyor…"),
    "Profile imported. Check its connection status in VPN.": ("Profil importiert. Verbindungsstatus unter VPN prüfen.", "Profil içe aktarıldı. Bağlantı durumunu VPN’de kontrol edin."),
    "Enter an absolute path to a .conf file.": ("Absoluten Pfad zu einer .conf-Datei eingeben.", "Bir .conf dosyasının tam yolunu girin."),
    "Use 1–15 letters, numbers, dots, underscores or hyphens before .conf.": ("Vor .conf 1–15 Buchstaben, Ziffern, Punkte, Unter- oder Bindestriche verwenden.", ".conf öncesinde 1–15 harf, rakam, nokta, alt çizgi veya tire kullanın."),
    "Choose a readable file you own. Avoid links and shared write access.": ("Eigene lesbare Datei wählen. Keine Links oder Schreibrechte für andere.", "Size ait okunabilir bir dosya seçin. Bağlantı veya ortak yazma izni kullanmayın."),
    "The file changed. Review it again.": ("Datei geändert. Erneut prüfen.", "Dosya değişti. Yeniden gözden geçirin."),
    "The file is empty.": ("Die Datei ist leer.", "Dosya boş."),
    "A profile or device already uses this name.": ("Ein Profil oder Gerät hat bereits diesen Namen.", "Bir profil veya aygıt bu adı zaten kullanıyor."),
    "Cannot prepare a private import.": ("Geschützter Import nicht möglich.", "Güvenli içe aktarma hazırlanamadı."),
    "Import failed. Check the file and your permissions.": ("Import fehlgeschlagen. Datei und Berechtigungen prüfen.", "İçe aktarılamadı. Dosyayı ve izinlerinizi denetleyin."),
    "Import unconfirmed. Check VPN profiles before retrying.": ("Import unbestätigt. Vor erneutem Versuch VPN-Profile prüfen.", "İçe aktarma doğrulanamadı. Tekrar denemeden önce VPN profillerini kontrol edin."),
    "Inactive": ("Inaktiv", "Etkin değil"),
    "Invalid connection details": ("Ungültige Verbindungsdetails", "Geçersiz bağlantı ayrıntıları"),
    "Connection changed. Refresh to check.": ("Verbindung geändert. Bitte aktualisieren.", "Bağlantı değişti. Kontrol etmek için yenileyin."),
    "Could not change the saved network.": ("WLAN-Profil konnte nicht geändert werden.", "Kayıtlı ağ değiştirilemedi."),
    "Options": ("Optionen", "Seçenekler"),
    "No preview": ("Keine Vorschau", "Önizleme yok"),
    "Show on Lock Screen": ("Auf dem Sperrbildschirm zeigen", "Kilit ekranında göster"),
    "Reset to Default": ("Auf Standard zurücksetzen", "Varsayılana dön"),
    "Undo Reset": ("Zurücksetzen widerrufen", "Sıfırlamayı geri al"),
    "Both screens will use the FinnOS default. Photos are kept.": ("Beide nutzen das Standardbild von FinnOS. Fotos bleiben erhalten.", "İki ekran da FinnOS varsayılanını kullanacak. Fotoğraflar korunur."),
    "Choose a lock screen picture in the gallery.": ("Wähle ein Sperrbild in der Galerie.", "Galeriden bir kilit ekranı resmi seçin."),
    "Changing the desktop will keep this lock screen picture.": ("Bei einem neuen Schreibtischbild bleibt dieses Sperrbild erhalten.", "Masaüstü değişse de bu kilit ekranı resmi korunur."),
    "Keep current": ("Beibehalten", "Mevcut"),
    "Unchanged": ("Unverändert", "Değişmedi"),
    "IPv4 gateway": ("IPv4-Gateway", "IPv4 ağ geçidi"),
    "Enter a subnet mask or a prefix from 1 to 32.": ("Subnetzmaske oder Präfix von 1 bis 32 eingeben.", "Alt ağ maskesi veya 1 ile 32 arasında bir ön ek girin."),
    "Use DNS supplied by the network.": ("Vom Netzwerk bereitgestellte DNS-Server verwenden.", "Ağın sağladığı DNS sunucularını kullanın."),
    "Get the IPv4 address automatically.": ("IPv4-Adresse automatisch beziehen.", "IPv4 adresini otomatik olarak alın."),
    "This profile will not use IPv4.": ("Dieses Profil verwendet kein IPv4.", "Bu profil IPv4 kullanmaz."),
    "This clears saved DNS servers and search domains.": ("Gespeicherte DNS-Server und Suchdomains werden gelöscht.", "Kayıtlı DNS sunucuları ve arama alan adları silinir."),
    "This clears the saved address and gateway.": ("Gespeicherte Adresse und Gateway werden gelöscht.", "Kayıtlı adres ve ağ geçidi silinir."),
    "IPv6 global": ("Globale IPv6-Adresse", "Genel IPv6 adresi"),
    "IPv6 link-local": ("Verbindungslokale IPv6-Adresse", "Bağlantı yerel IPv6 adresi"),
    "IPv6 unique local": ("Eindeutige lokale IPv6-Adresse", "Benzersiz yerel IPv6 adresi"),
    "IPv6 gateway": ("IPv6-Gateway", "IPv6 ağ geçidi"),
    "IPv6 DNS": ("IPv6-DNS", "IPv6 DNS"),
    "Automatic MTU": ("Automatische MTU", "Otomatik MTU"),
    "Configured MTU  %1": ("Konfigurierte MTU  %1", "Yapılandırılan MTU  %1"),
    "Current MTU": ("Aktuelle MTU", "Geçerli MTU"),
    "Cloned MAC": ("Geklonte MAC-Adresse", "Klonlanmış MAC"),
    "MTU": ("MTU", "MTU"),
    "Enter an MTU from 576 to 9000 or clear the field.": ("MTU von 576 bis 9000 eingeben oder Feld leeren.", "576 ile 9000 arasında bir MTU girin veya alanı temizleyin."),
    "Use a unicast address like 02:00:00:00:00:01.": ("Unicast-Adresse wie 02:00:00:00:00:01 verwenden.", "02:00:00:00:00:01 gibi bir tek noktaya yayın adresi girin."),
    "Saved settings apply on reconnect.": ("Änderungen gelten ab der nächsten Verbindung.", "Kayıtlı ayarlar yeniden bağlanınca uygulanır."),
    "Link speed": ("Verbindungsgeschwindigkeit", "Bağlantı hızı"),
    "Driver": ("Treiber", "Sürücü"),
    "%1 Gb/s": ("%1 Gbit/s", "%1 Gb/sn"),
    "%1 Mb/s": ("%1 Mbit/s", "%1 Mb/sn"),
    "Configured IPv4": ("Konfigurierte IPv4-Adresse", "Yapılandırılan IPv4"),
    "Configured gateway": ("Konfiguriertes Gateway", "Yapılandırılan ağ geçidi"),
    "Configured DNS": ("Konfiguriertes DNS", "Yapılandırılan DNS"),
    "Configured domains": ("Konfigurierte Domains", "Yapılandırılan alan adları"),
    "Custom only": ("Nur eigene", "Yalnızca özel"),
    "Auto DNS allowed": ("Auto-DNS erlaubt", "Otomatik DNS açık"),
    "Proxy mode": ("Proxy-Modus", "Proxy modu"),
    "Apply to clear the FinnOS proxy.": ("Zum Entfernen des FinnOS-Proxys anwenden.", "FinnOS proxy ayarını kaldırmak için uygulayın."),
    "Cannot read proxy settings.": ("Proxy-Einstellungen nicht lesbar.", "Proxy ayarları okunamadı."),
    "Use full Settings for this proxy configuration.": ("Diese Proxy-Konfiguration in den vollständigen Einstellungen bearbeiten.", "Bu proxy yapılandırması için tam Ayarlar uygulamasını kullanın."),
    "Proxy settings changed. Refresh to check.": ("Proxy-Einstellungen geändert. Bitte aktualisieren.", "Proxy ayarları değişti. Kontrol etmek için yenileyin."),
    "Cannot confirm proxy settings. Refresh to check.": ("Proxy-Einstellungen nicht bestätigt. Bitte aktualisieren.", "Proxy ayarları doğrulanmadı. Kontrol etmek için yenileyin."),
    "Enter a proxy URL without credentials, paths or spaces.": ("Proxy-URL ohne Anmeldedaten, Pfade oder Leerzeichen eingeben.", "Kimlik bilgisi, yol veya boşluk içermeyen bir proxy adresi girin."),
    "Use comma-separated hosts, domains or CIDRs.": ("Hosts, Domains oder CIDR-Netze mit Kommas trennen.", "Ana bilgisayarları, alan adlarını veya CIDR bloklarını virgülle ayırın."),
    "Use HTTP proxy": ("HTTP-Proxy verwenden", "HTTP proxy kullan"),
    "Saved. Sign in again to use these settings.": ("Gespeichert. Zum Anwenden erneut anmelden.", "Kaydedildi. Uygulamak için yeniden oturum açın."),
    "Use HTTP, HTTPS or SOCKS5 without credentials.": ("HTTP, HTTPS oder SOCKS5 ohne Anmeldedaten verwenden.", "Kimlik bilgisi olmadan HTTP, HTTPS veya SOCKS5 kullanın."),
    "No manual proxy set here.": ("Hier ist kein manueller Proxy eingerichtet.", "Burada elle ayarlanmış proxy yok."),
    "%1 min": ("%1 Min.", "%1 dk."),
    "Auto-lock changed. Refresh and try again.": ("Sperrzeit geändert. Bitte aktualisieren.", "Kilit süresi değişti. Yenileyip tekrar deneyin."),
    "Cannot read auto-lock settings.": ("Sperreinstellungen nicht verfügbar.", "Kilit ayarları okunamadı."),
    "Cannot confirm auto-lock. Refresh to check.": ("Sperrzeit unbestätigt. Bitte aktualisieren.", "Kilit süresi doğrulanmadı. Yenileyin."),
    "The screen will stay unlocked when idle.": ("Bei Inaktivität bleibt der Bildschirm entsperrt.", "Boştayken ekran kilitlenmez."),
    "Reading settings…": ("Einstellungen werden gelesen…", "Ayarlar okunuyor…"),
    "Finish this change before editing the wallpaper.": ("Zuerst die Sperrzeit speichern oder verwerfen.", "Önce süre değişikliğini kaydedin veya iptal edin."),
    "Apply to": ("Anwenden auf", "Uygulanacak yer"),
    "Wallpaper name unavailable.": ("Kein freier Bildname verfügbar.", "Duvar kâğıdı adı kullanılamıyor."),
    "Go back to apply this photo.": ("Zum Anwenden des Fotos zurückgehen.", "Fotoğrafı uygulamak için geri dönün."),
    "Go back to import this photo.": ("Zum Importieren des Fotos zurückgehen.", "Fotoğrafı içe aktarmak için geri dönün."),
    "Preview": ("Vorschau", "Önizleme"),
    "Return to the gallery to save.": ("Zum Speichern zurück zur Galerie.", "Kaydetmek için galeriye dönün."),
    "Choose a supported photo in your home folder.": ("Wähle ein unterstütztes Foto aus deinem persönlichen Ordner.", "Ev klasöründen desteklenen bir fotoğraf seç."),
    "Cannot read photo folder.": ("Fotoordner nicht lesbar.", "Fotoğraf klasörü okunamadı."),
    "Folder": ("Ordner", "Klasör"),
    "Home folder": ("Persönlich", "Ana klasör"),
    "Open a folder to find photos.": ("Ordner öffnen, um Fotos zu sehen.", "Fotoğrafları görmek için bir klasör açın."),
    "Apply uses the original without copying it.": ("Das Original wird ohne Kopie verwendet.", "Özgün resim kopyalanmadan kullanılır."),
    "My Wallpapers": ("Eigene Bilder", "Duvar kâğıtlarım"),
    "Desktop wallpaper updated": ("Schreibtischbild aktualisiert", "Masaüstü resmi güncellendi"),
    "Lock Screen wallpaper updated": ("Sperrbild aktualisiert", "Kilit ekranı resmi güncellendi"),
    "Desktop & Lock Screen wallpaper updated": ("Beide Hintergrundbilder aktualisiert", "Her iki arka plan güncellendi"),
    "Restored FinnOS default wallpaper": ("FinnOS-Standardbild wiederhergestellt", "FinnOS varsayılan resmi geri yüklendi"),
    "Desktop wallpaper reset": ("Schreibtischbild zurückgesetzt", "Masaüstü resmi sıfırlandı"),
    "Lock Screen follows Desktop": ("Sperrbildschirm wie Schreibtisch", "Kilit ekranı masaüstünü izliyor"),
    "Photo moved to Trash": ("Foto im Papierkorb", "Fotoğraf çöp kutusuna taşındı"),
    "Library": ("Mediathek", "Kitaplık"),
    "Move photo to Trash?": ("Foto in den Papierkorb legen?", "Fotoğraf çöpe taşınsın mı?"),
    "Reset wallpaper first?": ("Zuerst zurücksetzen?", "Önce sıfırlansın mı?"),
    "Lock screen will follow desktop": ("Sperrbildschirm wie Schreibtisch", "Kilit ekranı masaüstünü izler"),
    "Desktop will use the default": ("Standardbild für den Schreibtisch", "Masaüstü varsayılana döner"),
    "Desktop and lock screen will use the default": ("Standard für Schreibtisch und Sperrbildschirm", "Masaüstü ve kilit ekranı varsayılana döner"),
    "Reset": ("Zurücksetzen", "Sıfırla"),
    "Resetting wallpaper…": ("Bild wird zurückgesetzt…", "Duvar kâğıdı sıfırlanıyor…"),
    "The photo stays here. Choose × again to move it to Trash.": ("Das Foto bleibt hier. Zum Verschieben in den Papierkorb erneut × wählen.", "Fotoğraf burada kalır. Çöpe taşımak için tekrar × seçin."),
    "Reset unconfirmed. Cancel and refresh.": ("Zurücksetzen unbestätigt. Abbrechen und aktualisieren.", "Sıfırlama doğrulanamadı. İptal edip yenileyin."),
    "Only this file in My Wallpapers will move.": ("Nur diese Datei in „Eigene Bilder“ wird verschoben.", "Yalnızca Duvar kâğıtlarım’daki bu dosya taşınır."),
    "Move to Trash": ("In den Papierkorb", "Çöpe taşı"),
    "Moving to Trash…": ("Wird in den Papierkorb gelegt…", "Çöpe taşınıyor…"),
    "The complete name must be visible.": ("Der vollständige Name muss sichtbar sein.", "Dosya adının tamamı görünmelidir."),
    "Photo or settings changed. Cancel and refresh.": ("Foto oder Einstellungen geändert. Abbrechen und aktualisieren.", "Fotoğraf veya ayarlar değişti. İptal edip yenileyin."),
    "Cannot move this photo to Trash.": ("Foto kann nicht in den Papierkorb gelegt werden.", "Bu fotoğraf çöpe taşınamıyor."),
    "Move unconfirmed. Check Trash and refresh.": ("Verschieben unbestätigt. Papierkorb prüfen und Ansicht aktualisieren.", "Taşıma doğrulanamadı. Çöpü kontrol edip yenileyin."),
    "Cannot create wallpaper library.": ("Bilderordner konnte nicht erstellt werden.", "Duvar kâğıdı klasörü oluşturulamadı."),
    "Import saves a copy and applies it.": ("Das Bild wird kopiert und als Hintergrund festgelegt.", "Resim kopyalanır ve duvar kâğıdı olarak uygulanır."),
    "Choose another folder or open full Settings.": ("Anderen Ordner wählen oder Einstellungen öffnen.", "Başka bir klasör seçin veya tam Ayarlar’ı açın."),
    "Add a PNG, JPEG, WebP or BMP from a local folder.": ("PNG, JPEG, WebP oder BMP aus einem Ordner hinzufügen.", "Yerel klasörden PNG, JPEG, WebP veya BMP ekleyin."),
    "Wallpaper changed. Refresh and try again.": ("Hintergrund geändert. Aktualisieren und erneut versuchen.", "Duvar kâğıdı değişti. Yenileyip tekrar deneyin."),
    "Schedule changed. Refresh and try again.": ("Zeitplan geändert. Aktualisieren und erneut versuchen.", "Zamanlama değişti. Yenileyip tekrar deneyin."),
    "Picture changed. Refresh and try again.": ("Bild geändert. Aktualisieren und erneut versuchen.", "Resim değişti. Yenileyip tekrar deneyin."),
    "Reading schedules…": ("Zeitpläne werden gelesen…", "Zamanlamalar okunuyor…"),
    "Manual selection turns off its schedule.": ("Manuelle Auswahl deaktiviert den Zeitplan.", "Elle seçim zamanlamayı kapatır."),
    "From": ("Von", "Başlangıç"),
    "To": ("Bis", "Bitiş"),
    "Enter two valid, different times for each schedule.": ("Pro Zeitplan zwei verschiedene gültige Zeiten eingeben.", "Her zamanlama için iki farklı geçerli saat girin."),
    "Type four digits or use ↑ and ↓ to adjust the time.": ("Vier Ziffern eingeben oder mit ↑ und ↓ ändern.", "Dört rakam girin veya saati ↑ ve ↓ ile ayarlayın."),
    "Cannot read schedules": ("Zeitpläne nicht lesbar", "Zamanlamalar okunamadı"),
    "On-device models": ("Modelle auf diesem Gerät", "Aygıttaki modeller"),
    "API providers": ("API-Anbieter", "API sağlayıcıları"),
    "Assistant": ("Assistent", "Asistan"),
    "Shortcuts": ("Kurzbefehle", "Kestirmeler"),
    "Ask from an app": ("In einer App fragen", "Uygulamadan sor"),
    "Ctrl + Shift + Space": ("Strg + Umschalt + Leertaste", "Ctrl + Shift + Boşluk"),
    "Ask from Search": ("In der Suche fragen", "Arama’dan sor"),
    "Start with ?": ("Mit ? beginnen", "? ile başla"),
    "Open full FinnIntelligence settings": ("Alle FinnIntelligence-Einstellungen öffnen", "Tüm FinnIntelligence ayarlarını aç"),
    "Cannot open FinnIntelligence": ("FinnIntelligence konnte nicht geöffnet werden", "FinnIntelligence açılamadı"),
    "Cannot check FinnIntelligence": ("FinnIntelligence konnte nicht geprüft werden", "FinnIntelligence denetlenemedi"),
    "Both": ("Beide", "Her ikisi"),
    "No wallpapers found.": ("Keine Hintergrundbilder gefunden.", "Duvar kâğıdı bulunamadı."),
    "Install cwebp for PNG and JPEG previews.": ("Für PNG- und JPEG-Vorschaubilder cwebp installieren.", "PNG ve JPEG önizlemeleri için cwebp yükleyin."),
    "Install dwebp to view wallpapers.": ("Zum Anzeigen der Bilder dwebp installieren.", "Duvar kâğıtlarını görmek için dwebp yükleyin."),
    "Some previews are unavailable.": ("Einige Vorschaubilder fehlen.", "Bazı önizlemeler kullanılamıyor."),
    "Cannot read wallpapers or preferences.": ("Hintergrundbilder oder Einstellungen nicht lesbar.", "Duvar kâğıtları veya tercihler okunamadı."),
    "Reading wallpapers…": ("Hintergrundbilder werden geladen…", "Duvar kâğıtları okunuyor…"),
    "%1 of %2": ("%1 von %2", "%1 / %2"),
    "The lock screen will follow the desktop.": ("Der Sperrbildschirm übernimmt das Schreibtischbild.", "Kilit ekranı masaüstü resmini kullanacak."),
    "Choose a separate lock screen wallpaper.": ("Eigenes Bild für den Sperrbildschirm wählen.", "Kilit ekranı için ayrı bir resim seçin."),
    "The lock screen follows the desktop.": ("Der Sperrbildschirm nutzt das Schreibtischbild.", "Kilit ekranı masaüstü resmini kullanıyor."),
    "The lock screen uses a separate wallpaper.": ("Der Sperrbildschirm hat ein eigenes Bild.", "Kilit ekranı ayrı bir resim kullanıyor."),
    "Schedule read interrupted": ("Lesen der Zeitpläne unterbrochen", "Zamanlama okuma işlemi kesildi"),
    "Cannot open Settings": ("Einstellungen konnten nicht geöffnet werden", "Ayarlar açılamadı"),
    "Cannot save appearance": ("Darstellung konnte nicht gesichert werden", "Görünüm kaydedilemedi"),
    "Session request interrupted": ("Sitzungsanfrage unterbrochen", "Oturum isteği kesildi"),
    "Checking outputs…": ("Ausgaben werden geprüft…", "Çıkışlar denetleniyor…"),
    "System sounds unavailable": ("Systemtöne nicht verfügbar", "Sistem sesleri kullanılamıyor"),
    "Back to Sound": ("Zurück zu Ton", "Ses ayarlarına dön"),
    "Checking output…": ("Ausgabe wird geprüft…", "Çıkış denetleniyor…"),
    "Output unavailable": ("Ausgabe nicht verfügbar", "Çıkış kullanılamıyor"),
    "Unmute": ("Ton an", "Sesi aç"),
    "Open full sound settings": ("Alle Toneinstellungen öffnen", "Tüm ses ayarlarını aç"),
    "Unknown output level": ("Ausgabelautstärke unbekannt", "Çıkış sesi düzeyi bilinmiyor"),
    "Cannot access audio output": ("Kein Zugriff auf die Audioausgabe", "Ses çıkışına erişilemiyor"),
    "Audio request interrupted": ("Audioanfrage unterbrochen", "Ses isteği kesintiye uğradı"),
    "Cannot identify audio outputs": ("Audioausgaben nicht erkannt", "Ses çıkışları belirlenemedi"),
    "No audio output available": ("Keine Audioausgabe verfügbar", "Kullanılabilir ses çıkışı yok"),
    "No default output": ("Keine Standardausgabe", "Varsayılan çıkış yok"),
    "Outputs changed. Choose an output again.": ("Ausgaben geändert. Erneut auswählen.", "Çıkışlar değişti. Yeniden seçin."),
    "Output change could not be confirmed": ("Ausgabewechsel nicht bestätigt", "Çıkış değişikliği doğrulanamadı"),
    "Device query timed out": ("Zeitüberschreitung bei Geräteabfrage", "Aygıt sorgusu zaman aşımına uğradı"),
    "Invalid device response": ("Ungültige Geräteantwort", "Geçersiz aygıt yanıtı"),
    "Output level changed. Try again.": ("Lautstärke geändert. Erneut versuchen.", "Ses düzeyi değişti. Yeniden deneyin."),
    "Volume change could not be confirmed": ("Lautstärkeänderung nicht bestätigt", "Ses değişikliği doğrulanamadı"),
    "Configured": ("Eingerichtet", "Yapılandırıldı"),
    "Checking compatibility runtimes…": ("Laufzeitumgebungen werden geprüft…", "Çalışma ortamları denetleniyor…"),
    "Darwin runtime · Mach-O, SwiftUI and AppKit": ("Darwin-Laufzeit · Mach-O, SwiftUI und AppKit", "Darwin ortamı · Mach-O, SwiftUI ve AppKit"),
    "Engine found": ("Engine gefunden", "Motor bulundu"),
    "Engine missing": ("Engine fehlt", "Motor eksik"),
    "FUSE available": ("FUSE verfügbar", "FUSE kullanılabilir"),
    "FUSE unavailable": ("FUSE nicht verfügbar", "FUSE kullanılamıyor"),
    "No runtime information available": ("Keine Laufzeitinformationen verfügbar", "Çalışma ortamı bilgisi yok"),
    "Not found": ("Nicht gefunden", "Bulunamadı"),
    "Not on PATH": ("Nicht im PATH", "PATH içinde yok"),
    "Not ready": ("Nicht bereit", "Hazır değil"),
    "On PATH": ("Im PATH", "PATH içinde"),
    "Open full compatibility settings": ("Alle Kompatibilitätseinstellungen öffnen", "Tüm uyumluluk ayarlarını aç"),
    "OpenHarmony runtime · HAP and ArkUI": ("OpenHarmony-Laufzeit · HAP und ArkUI", "OpenHarmony ortamı · HAP ve ArkUI"),
    "Prefix initialized": ("Präfix eingerichtet", "Ön ek hazır"),
    "Prefix not ready": ("Präfix nicht bereit", "Ön ek hazır değil"),
    "Runner found": ("Runner gefunden", "Çalıştırıcı bulundu"),
    "Runner missing": ("Runner fehlt", "Çalıştırıcı eksik"),
    "Sandboxed Linux desktop apps": ("Linux-Desktop-Apps in der Sandbox", "Yalıtılmış Linux masaüstü uygulamaları"),
    "Support for mounting AppImage files": ("Einbinden von AppImage-Dateien", "AppImage dosyalarını bağlama desteği"),
    "Wine executable check only": ("Nur Wine-Programmdatei geprüft", "Yalnızca Wine dosyası denetlendi"),
    "Wine or Proton": ("Wine oder Proton", "Wine veya Proton"),
    "X11 apps on the current Wayland session": ("X11-Apps in dieser Wayland-Sitzung", "Bu Wayland oturumundaki X11 uygulamaları"),
    "apklayer · Android apps in Wayland windows": ("apklayer · Android-Apps in Wayland-Fenstern", "apklayer · Wayland pencerelerinde Android uygulamaları"),
    "%1 available modes": ("%1 verfügbare Modi", "%1 kullanılabilir mod"),
    "1 available mode": ("1 verfügbarer Modus", "1 kullanılabilir mod"),
    "Available on %1": ("Verfügbar auf %1", "%1 üzerinde kullanılabilir"),
    "Backlight setting": ("Hintergrundbeleuchtung", "Arka ışık ayarı"),
    "Cannot read display connectors": ("Anzeigeanschlüsse nicht lesbar", "Ekran bağlantı noktaları okunamıyor"),
    "Connection status unavailable": ("Verbindungsstatus nicht verfügbar", "Bağlantı durumu bilinmiyor"),
    "Displays": ("Bildschirme", "Ekranlar"),
    "No connected displays reported": ("Keine verbundenen Bildschirme gemeldet", "Bağlı ekran bildirilmedi"),
    "No modes reported": ("Keine Modi gemeldet", "Mod bildirilmedi"),
    "Open full display settings": ("Alle Anzeigeeinstellungen öffnen", "Tüm ekran ayarlarını aç"),
    "Reading displays…": ("Bildschirme werden ausgelesen…", "Ekranlar okunuyor…"),
    "Open Settings": ("Einstellungen öffnen", "Ayarları aç"),
    "Invalid display modes": ("Ungültige Anzeigemodi", "Geçersiz ekran modları"),
    "Requesting display mode…": ("Anzeigemodus wird angefordert…", "Ekran modu isteniyor…"),
    "Save for the next restart.": ("Für den nächsten Neustart speichern.", "Sonraki başlatma için kaydedin."),
    "Save sends a request to the virtual display.": ("Beim Sichern wird der Modus für die virtuelle Anzeige angefordert.", "Kaydet, sanal ekrana bir mod isteği gönderir."),
    "Requested %1. Check the virtual display.": ("%1 angefordert. Virtuelle Anzeige überprüfen.", "%1 istendi. Sanal ekranı kontrol edin."),
    "Mode request unconfirmed. Refresh to check.": ("Anfrage nicht bestätigt. Zum Prüfen aktualisieren.", "Mod isteği doğrulanmadı. Kontrol etmek için yenileyin."),
    "Display or preferences changed. Refresh to try again.": ("Anzeige oder Einstellungen geändert. Bitte aktualisieren.", "Ekran veya tercihler değişti. Tekrar denemek için yenileyin."),
    "Could not request this mode. Refresh to check.": ("Modus konnte nicht angefordert werden. Bitte aktualisieren.", "Bu mod istenemedi. Kontrol etmek için yenileyin."),
    "Cannot list network interfaces": ("Netzwerkschnittstellen nicht verfügbar", "Ağ arayüzleri listelenemiyor"),
    "Cannot read interface details": ("Schnittstellendaten nicht lesbar", "Arayüz bilgileri okunamıyor"),
    "UP": ("Aktiv", "Etkin"),
    "DOWN": ("Inaktiv", "Devre dışı"),
    "UNKNOWN": ("Unbekannt", "Bilinmiyor"),
    "No address assigned": ("Keine Adresse zugewiesen", "Adres atanmadı"),
    "No non-loopback interfaces": ("Nur Loopback-Schnittstellen", "Geri döngü dışında arayüz yok"),
    "Open full network settings": ("Alle Netzwerkeinstellungen öffnen", "Tüm ağ ayarlarını aç"),
    "Reading network interfaces…": ("Netzwerkschnittstellen werden gelesen…", "Ağ arayüzleri okunuyor…"),
    "%1 cycles": ("%1 Zyklen", "%1 döngü"),
    "%1 of %2 Wh": ("%1 von %2 Wh", "%1 / %2 Wh"),
    "%1 of %2 mAh": ("%1 von %2 mAh", "%1 / %2 mAh"),
    "1 cycle": ("1 Zyklus", "1 döngü"),
    "Battery status unavailable": ("Akkustatus nicht verfügbar", "Pil durumu bilinmiyor"),
    "Not charging": ("Lädt nicht", "Şarj olmuyor"),
    "Open full power settings": ("Alle Energieeinstellungen öffnen", "Tüm güç ayarlarını aç"),
    "Reading power information…": ("Energiedaten werden gelesen…", "Güç bilgileri okunuyor…"),
    "Batteries": ("Akkus", "Piller"),
    "Device battery": ("Geräteakku", "Cihaz pili"),
    "USB power": ("USB-Stromversorgung", "USB gücü"),
    "USB-C power": ("USB-C-Stromversorgung", "USB-C gücü"),
    "USB Power Delivery": ("USB Power Delivery", "USB Power Delivery"),
    "Wireless charging": ("Kabelloses Laden", "Kablosuz şarj"),
    "Multiple sources": ("Mehrere Stromquellen", "Birden çok kaynak"),
    "Admin group": ("Administratorgruppe", "Yönetici grubu"),
    "User ID": ("Benutzer-ID", "Kullanıcı kimliği"),
    "Account type": ("Kontotyp", "Hesap türü"),
    "Manage accounts in full Settings.": ("Konten in den vollständigen Einstellungen verwalten.", "Hesapları tam Ayarlar uygulamasında yönetin."),
    "Local": ("Lokal", "Yerel"),
    "Managed": ("Verwaltet", "Yönetilen"),
    "No local user accounts found": ("Keine lokalen Benutzerkonten gefunden", "Yerel kullanıcı hesabı bulunamadı"),
    "Open full user settings": ("Alle Benutzereinstellungen öffnen", "Tüm kullanıcı ayarlarını aç"),
    "Primary": ("Primär", "Birincil"),
    "Reading users…": ("Konten werden gelesen…", "Kullanıcılar okunuyor…"),
    "Change unconfirmed. Refresh to check.": ("Änderung unbestätigt. Bitte aktualisieren.", "Değişiklik doğrulanmadı. Tekrar yenileyin."),
    "Could not change radio power": ("Funkstatus konnte nicht geändert werden", "Kablosuz durum değiştirilemedi"),
    "Scanning for Wi-Fi networks…": ("WLANs werden gesucht…", "Wi-Fi ağları aranıyor…"),
    "Wi-Fi scan request failed.": ("WLAN-Suche fehlgeschlagen.", "Wi-Fi tarama isteği başarısız oldu."),
    "Radio changed. Review the latest status.": ("Funkstatus geändert. Bitte erneut prüfen.", "Kablosuz durum değişti. Tekrar kontrol edin."),
    "Checking radio power…": ("Funkstatus wird geprüft…", "Kablosuz durum denetleniyor…"),
    "Could not finish reading this list": ("Liste nicht vollständig gelesen", "Liste okunamadı"),
    "Turn on": ("Einschalten", "Aç"),
    "Turn off": ("Ausschalten", "Kapat"),
    "%1% signal": ("%1 % Signal", "Sinyal %%1"),
    "Blocked": ("Blockiert", "Engellendi"),
    "Cached": ("Im Cache", "Önbellekte"),
    "Cached networks": ("Netzwerke im Cache", "Önbellekteki ağlar"),
    "Invalid Wi-Fi response": ("Ungültige WLAN-Antwort", "Geçersiz Wi-Fi yanıtı"),
    "NetworkManager radio": ("NetworkManager-Funkmodul", "NetworkManager Wi-Fi"),
    "NetworkManager unavailable": ("NetworkManager nicht verfügbar", "NetworkManager kullanılamıyor"),
    "No Wi-Fi adapter reported": ("Kein WLAN-Adapter gemeldet", "Wi-Fi bağdaştırıcısı bildirilmedi"),
    "No named networks reported": ("Keine benannten Netzwerke gemeldet", "Adı olan bir ağ bildirilmedi"),
    "No security reported": ("Keine Sicherheitsangabe", "Güvenlik bilgisi yok"),
    "Open full Wi-Fi settings": ("Alle WLAN-Einstellungen öffnen", "Tüm Wi-Fi ayarlarını aç"),
    "Profile  %1": ("Profil  %1", "Profil  %1"),
    "Reading Wi-Fi status…": ("WLAN-Status wird gelesen…", "Wi-Fi durumu okunuyor…"),
    "connected": ("Verbunden", "Bağlı"),
    "disconnected": ("Getrennt", "Bağlı değil"),
    "unavailable": ("Nicht verfügbar", "Kullanılamıyor"),
    "unmanaged": ("Nicht verwaltet", "Yönetilmiyor"),
    "Bluetooth controller unavailable": ("Bluetooth-Adapter nicht verfügbar", "Bluetooth denetleyicisi kullanılamıyor"),
    "Bluetooth service unavailable": ("Bluetooth-Dienst nicht verfügbar", "Bluetooth servisi kullanılamıyor"),
    "Bluetooth scan active": ("Bluetooth-Suche läuft", "Bluetooth taraması sürüyor"),
    "Scanning for Bluetooth devices…": ("Bluetooth-Geräte werden gesucht…", "Bluetooth cihazları aranıyor…"),
    "Could not scan for Bluetooth devices.": ("Bluetooth-Suche fehlgeschlagen.", "Bluetooth taraması yapılamadı."),
    "Bluetooth scan unconfirmed. Refresh to check.": ("Suche unbestätigt. Bitte aktualisieren.", "Tarama doğrulanamadı. Yenileyin."),
    "Checking Bluetooth connection…": ("Bluetooth-Verbindung wird geprüft…", "Bluetooth bağlantısı kontrol ediliyor…"),
    "Device changed or unavailable. Check the list.": ("Gerät geändert oder nicht verfügbar. Liste prüfen.", "Aygıt değişti veya kullanılamıyor. Listeyi kontrol edin."),
    "Connection change unconfirmed. Refresh to check.": ("Verbindung unbestätigt. Bitte aktualisieren.", "Değişiklik doğrulanmadı. Kontrol için yenileyin."),
    "Could not change the Bluetooth connection.": ("Bluetooth-Verbindung konnte nicht geändert werden.", "Bluetooth bağlantısı değiştirilemedi."),
    "Default controller": ("Standardadapter", "Varsayılan denetleyici"),
    "Invalid Bluetooth device list": ("Ungültige Bluetooth-Geräteliste", "Geçersiz Bluetooth cihaz listesi"),
    "No Bluetooth controller reported": ("Kein Bluetooth-Adapter gemeldet", "Bluetooth denetleyicisi bildirilmedi"),
    "Not paired": ("Nicht gekoppelt", "Eşleştirilmedi"),
    "No paired or connected devices reported": ("Keine gekoppelten oder verbundenen Geräte", "Eşleşmiş veya bağlı cihaz bildirilmedi"),
    "Open full Bluetooth settings": ("Alle Bluetooth-Einstellungen öffnen", "Tüm Bluetooth ayarlarını aç"),
    "Reading Bluetooth status…": ("Bluetooth-Status wird gelesen…", "Bluetooth durumu okunuyor…"),
    "Unnamed device": ("Unbenanntes Gerät", "Adsız cihaz"),
    "Reload": ("Neu laden", "Yenile"),
    "Brightness…": ("Helligkeit…", "Parlaklık…"),
    "Adjust the backlight for each device.": ("Helligkeit je Gerät anpassen.", "Her cihazın arka ışığını ayarlayın."),
    "Invalid backlight response": ("Ungültige Helligkeitsangabe", "Geçersiz arka ışık yanıtı"),
    "Backlight changed. Refresh and try again.": ("Beleuchtung geändert. Bitte aktualisieren.", "Arka ışık değişti. Yenileyip tekrar deneyin."),
    "Cannot change brightness. Refresh to retry.": ("Änderung fehlgeschlagen. Bitte aktualisieren.", "Parlaklık değiştirilemedi. Tekrar yenileyin."),
    "Level unconfirmed. Refresh to check.": ("Stufe unbestätigt. Bitte aktualisieren.", "Düzey doğrulanmadı. Yenileyip kontrol edin."),
    "Backlight request interrupted": ("Helligkeitsanfrage unterbrochen", "Arka ışık isteği kesildi"),
    "Setting brightness…": ("Helligkeit wird angepasst…", "Parlaklık ayarlanıyor…"),
    "Reading backlights…": ("Beleuchtung wird ausgelesen…", "Arka ışıklar okunuyor…"),
    "Scale preference   %1": ("Skalierung   %1", "Ölçek tercihi   %1"),
    "Saving scale…": ("Skalierung wird gespeichert…", "Ölçek kaydediliyor…"),
    "Reading display settings…": ("Anzeige wird ausgelesen…", "Ekran ayarları okunuyor…"),
    "Scale unavailable": ("Skalierung nicht verfügbar", "Ölçek kullanılamıyor"),
    "Screen zoom": ("Bildschirmzoom", "Ekran yakınlaştırma"),
    "Ctrl+Alt with +, − or 0": ("Strg+Alt mit +, − oder 0", "Ctrl+Alt ile +, − veya 0"),
    "Saving screen zoom…": ("Bildschirmzoom wird gespeichert…", "Ekran yakınlaştırma kaydediliyor…"),
    "Screen zoom changed. Refresh and try again.": ("Zoom geändert. Bitte aktualisieren.", "Yakınlaştırma değişti. Yenileyip tekrar deneyin."),
    "Screen zoom changed during save.": ("Zoom beim Speichern geändert.", "Kaydederken yakınlaştırma değişti."),
    "Scale change interrupted": ("Skalierung unterbrochen", "Ölçek değişikliği kesildi"),
    "Changes apply immediately on supported desktops.": ("Gilt auf unterstützten Desktops sofort.", "Desteklenen masaüstlerinde hemen uygulanır."),
    "Scale changed. Refresh and try again.": ("Skalierung geändert. Bitte aktualisieren.", "Ölçek değişti. Yenileyip tekrar deneyin."),
    "Scale changed during save.": ("Skalierung beim Speichern geändert.", "Kaydederken ölçek değişti."),
    "Invalid display scale": ("Ungültige Skalierung", "Geçersiz ekran ölçeği"),
    "Missing display settings": ("Anzeigeeinstellungen fehlen", "Ekran ayarları eksik"),
    "Unsupported scale": ("Nicht unterstützte Skalierung", "Desteklenmeyen ölçek"),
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
    "Keyboard layout saved as %1": ("Tastaturbelegung %1 gespeichert", "Klavye düzeni %1 olarak kaydedildi"),
    "Choose a layout first": ("Zuerst Layout wählen", "Önce bir düzen seçin"),
    "Open full language settings": ("Alle Spracheinstellungen öffnen", "Tüm dil ayarlarını aç"),
    "Open full pointer settings": ("Alle Zeigereinstellungen öffnen", "Tüm işaretçi ayarlarını aç"),
    "Reading pointer settings…": ("Zeigereinstellungen werden gelesen…", "İşaretçi ayarları okunuyor…"),
    "Expected a regular settings file": ("Die Einstellungsdatei muss eine reguläre Datei sein.", "Ayar dosyası normal bir dosya olmalı."),
    "Home directory unavailable": ("Persönlicher Ordner nicht verfügbar", "Ev dizini kullanılamıyor"),
    "Invalid preference path": ("Ungültiger Pfad zur Einstellungsdatei", "Ayar dosyasının yolu geçersiz"),
    "Invalid preference": ("Ungültige Einstellung", "Geçersiz ayar"),
    "Settings changed during save": ("Einstellungen beim Sichern geändert", "Kaydetme sırasında ayarlar değişti"),
    "Saving pointer settings…": ("Zeigereinstellungen werden gespeichert…", "İşaretçi ayarları kaydediliyor…"),
    "Pointer request interrupted": ("Zeigeranfrage unterbrochen", "İşaretçi isteği kesildi"),
    "Pointer setting changed. Refresh and try again.": ("Zeigereinstellung geändert. Aktualisieren und erneut versuchen.", "İşaretçi ayarı değişti. Yenileyip tekrar deneyin."),
    "Pointer setting changed during save": ("Zeigereinstellung beim Sichern geändert", "İşaretçi ayarı kaydedilirken değişti"),
    "Missing pointer settings": ("Zeigereinstellungen fehlen", "İşaretçi ayarları eksik"),
    "Speed out of range": ("Geschwindigkeit außerhalb des zulässigen Bereichs", "Hız izin verilen aralığın dışında"),
    "Pointer size": ("Zeigergröße", "İmleç boyutu"),
    "Pointer size out of range": ("Zeigergröße außerhalb des zulässigen Bereichs", "İmleç boyutu izin verilen aralığın dışında"),
    "Default size  %1 px": ("Standardgröße  %1 px", "Varsayılan boyut  %1 px"),
    "The desktop applies the display scale to this size.": ("Der Schreibtisch passt diese Größe an die Anzeigeskalierung an.", "Masaüstü bu boyutu ekran ölçeğine göre ayarlar."),
    "Preview unavailable": ("Vorschau nicht verfügbar", "Önizleme kullanılamıyor"),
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
    "Dark Mode": ("Dunkelmodus", "Koyu mod"),
    "Eye Care and Dark Mode…": ("Augenschonen und Dunkelmodus…", "Göz konforu ve koyu mod…"),
    "%1 free": ("%1 frei", "%1 boş"),
    "Saving appearance…": ("Darstellung wird gespeichert…", "Görünüm kaydediliyor…"),
    "Opening Settings…": ("Einstellungen werden geöffnet…", "Ayarlar açılıyor…"),
    "Opening FinnIntelligence…": ("FinnIntelligence wird geöffnet…", "FinnIntelligence açılıyor…"),
}


def generate(source=SOURCE):
    german, turkish = (json.loads((source / f"{lang}.json").read_text(encoding="utf-8"))
                       for lang in ("de", "tr"))
    # These two FinnUI entries still repeat the English source. Prefer a
    # translated catalog entry as soon as one is available.
    for key, text in {"Hardware": "Donanım", "Applying…": "Uygulanıyor…"}.items():
        if turkish[key] == key:
            turkish[key] = text
    if set(SHARED) & NATIVE.keys() or len(set(SHARED)) != len(SHARED):
        raise ValueError("Duplicate Settings key")
    rows = [
        "// Generated by rust/native-settings/translations.py from FinnUI and native copy.",
        "#[rustfmt::skip]",
        "pub(super) const LABELS: &[(&str, &str, &str)] = &[",
    ]
    for key in sorted(SHARED + list(NATIVE)):
        row = [key]
        for i, catalog in enumerate((german, turkish)):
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
    parser.add_argument("--catalog-dir", type=Path, default=SOURCE,
                        help="FinnUI directory containing de.json and tr.json (defaults to src/ui/i18n)")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    try:
        output = generate(args.catalog_dir)
    except FileNotFoundError as exc:
        parser.error(f"Missing {exc.filename}. Pass --catalog-dir with the FinnUI catalog directory.")
    if args.check:
        if not TARGET.is_file() or TARGET.read_text(encoding="utf-8") != output:
            raise SystemExit("Run the same command without --check to refresh the Settings catalog.")
    else:
        TARGET.parent.mkdir(parents=True, exist_ok=True)
        TARGET.write_text(output, encoding="utf-8")
    print(f"Checked {len(SHARED) + len(NATIVE)} Settings messages in German and Turkish")
