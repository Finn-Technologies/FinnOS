# Screen reader

Install [finnos-accessibility](repo.md) or install Orca, AT-SPI, Speech Dispatcher and eSpeak NG. Open **Screen Reader** to run Orca manually. Use `orca --setup` for speech, keyboard and voice preferences.

The signed-in session follows `screen_reader=1` in the user's FinnOS settings. A [managed profile](managed-install.md) can turn this on during installation. For an existing account, save the preference under `~/.config/finn/settings`. Preserve the other lines and change the existing value if present. Set `screen_reader=0` to stop the managed reader. The session checks for saved changes regularly. Applications started while the setting is enabled receive Qt and GTK accessibility variables.

Orca starts after the login marker identifies the user. The greeter and first-boot assistant have their own lifecycles. A manually started reader stays under the user's control. If Orca is missing, check `journalctl -u finn-session`, install the dependencies and toggle the preference off and on again. An intentional quit lasts until the next toggle or login.

The session starts a private Speech Dispatcher on a local socket for the managed reader. This prevents a stalled speech connection after stopping and restarting Orca. Explicit `SPEECHD_ADDRESS` and `SPEECHD_SOCKET` overrides take precedence. A reader without the private backend can still use its own speech settings or braille.

Check output volume and the selected device if speech is silent. `spd-say -O` lists modules for the default speech service. `spd-say -l de "Test der Sprachausgabe"` checks German speech there. Check the managed reader separately by focusing a text field in Settings and typing a sample word.

Some controls in Settings expose labels to AT-SPI without sending a focus announcement on Tab. Screen reader support varies by application. Sticky keys and key filtering require support in the desktop input path.
