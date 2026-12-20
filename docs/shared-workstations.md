# Signing in on a shared workstation

Save your work and choose **Log out** in Settings. The next student can sign in at the greeter. The previous student can also sign back in immediately. Logging out ends the current desktop and closes its applications. Keeping multiple desktops open at once is still unsupported.

The login service starts the existing background PAM session before the desktop broker. This lets logind open a fresh session even while it still marks the previous one as closing. The broker and its applications stay in the system service's control group. The login service checks that the user manager is active and the private runtime directory and bus socket belong to the authenticated account. If startup fails, it returns to the greeter.

Install the matching `finn-login-auth` binary and `finn-user-runtime.service` together. First boot continues to use the provisioning account until setup writes the new user's login marker and service configuration. No account needs lingering enabled for desktop login.

For a failed sign-in, inspect `journalctl -b -u finn-login-auth -u finn-user-runtime -u finn-session`. For an active account, check `loginctl show-user USER -p State -p Linger` and `systemctl show finn-user-runtime finn-session finn-shell finn-wallpaper -p User`. All four services should name the same account. See the [two-account VM test](testing.md) for a repeatable check.

For the opt-in SSSD roster, Kerberos tickets and the directory lock-screen limitation, see [School accounts](directory-login.md).
