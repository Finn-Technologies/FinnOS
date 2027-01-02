# School accounts on shared PCs

Directory login is an opt-in pilot for the graphical greeter. Keep a working local administrator on each machine. The school operates the directory, issues credentials and controls access. Enrolling a name here only adds a sign-in choice. It does not create a local password or grant administrator privileges.

**Test on a spare PC first.** Directory password unlock requires both the updated Qt shell and the [Rust login service](rust-session-services.md#native-installation-images). Full native images include both. Classic installations and systems rolled back to the original login service have local-only unlock. Verify the combination before deployment: lock a test session, reject an incorrect password, then unlock with the directory password.

The Rust service pins the name, UID and primary GID for the session. The shell checks that identity and uses the same PAM authentication and account policy as login. If the provider is offline and credential caching is disabled, leave the session locked, restore connectivity and retry once SSSD is online. No local password substitutes for the directory account. As a last resort an administrator can end a locked session with `sudo /usr/local/libexec/finn-login-auth --logout`, which closes applications and loses unsaved work.

## Prepare the identity provider

Install the matching login service and the [shared workstation runtime](shared-workstations.md). Set up SSSD, its NSS and PAM modules and the school's trust chain on the target. Configure the provider first, independently of the greeter. Consult `sssd-ldap(5)`, `sssd-ad(5)` and `pam_sss(8)` for provider settings.

- For LDAP, require certificate verification and use LDAPS or authenticated StartTLS. Use the school's CA, restrict sign-in with an access policy and protect the SSSD configuration with mode `0600`. The test directory used encrypted LDAP, POSIX user records, a local allow-list in SSSD and `cache_credentials = false`.
- For Active Directory, have the domain administrator join each machine with its own machine identity. Configure DNS, time, the host keytab, domain access policy and SSSD's AD provider. Use one unambiguous domain for short names. Confirm the provider allows the `finn-login-directory` PAM service under school policy. The enrollment tool performs no domain join and needs no domain administrator password. The test domain used `ad_gpo_map_interactive = +finn-login-directory` with group policy enforcement enabled. Verify the host keytab version matches the computer account and that the machine can read the policy share.
- For Kerberos single sign-on, configure the school's realm and use the same credential cache for SSSD and desktop clients. The tested setup uses `krb5_ccname_template = KCM:` in the SSSD domain, `default_ccache_name = KCM:` in the Kerberos library configuration and an active `sssd-kcm.socket`. See `sssd-krb5(5)` and `sssd-kcm(8)`. A Kerberos-aware service must also have its own service principal. Browser and cloud account sign-in depend on the individual service.

Enable `sss` for the passwd and group databases in NSS while retaining local lookups. Check both `getent -s sss passwd lisa` and `getent passwd lisa`, then run `id lisa`. Use the school's actual short names. Audit group memberships including administrative groups. Keep machine keytabs, bind secrets and student passwords out of the image, profiles, command arguments and enrollment files.

## Enroll a roster

The school image installs `finn-directory.py` and `finn-login-directory.pam` together under `/usr/local/libexec/finn-school/`. On older installations, have an administrator install both files from a verified matching revision of `vm/` into that root-owned directory with mode `0644`. Check the source and its parent directories before running it as root. Do not run a student-writable copy. The PAM template must be a regular root-owned file with no group or other write permission.

Each roster holds 1 to 128 unique short names of at most 32 characters. Start with a lowercase ASCII letter or underscore and use only lowercase letters, digits, underscores and hyphens. The primary UID and GID must be in 3000–59999 or 65536–2147483647, with no local name, UID or primary GID collision. Use a private directory at `/home/NAME` owned by the student with mode `0700`, and one of `/bin/bash`, `/bin/sh` or `/bin/zsh`. The tool can create missing homes. It refuses to change ownership of existing homes.

Sign out first. From an administrator console, run the following with the complete roster of students assigned to this PC.

```sh
sudo python3 -I /usr/local/libexec/finn-school/finn-directory.py check --create-homes lisa mark
sudo python3 -I /usr/local/libexec/finn-school/finn-directory.py enable --create-homes lisa mark
```

The check reads current identities and reports missing homes. Enabling replaces the roster, installs a separate PAM stack at `/etc/pam.d/finn-login-directory`, records the pinned IDs in a systemd drop-in and refreshes the greeter. Keep `--create-homes` off if another service provisions private homes. Run the same commands with `--session-kcm` for the KCM configuration described above. Repeat on each enrolled workstation. Remove access at the provider when a student leaves.

For a sign-in test, use one permitted and one denied student. Verify the active UID with `id` in Terminal and look at the owner of a newly saved file. With Kerberos, use `klist` and request a service ticket with `kvno cifs/server.school.example` using the real service name. Test sign-out, a second student, and a local sign-in during a directory outage. Never use an existing student's credentials for automated checks.

## Pilot checks

In an isolated ARM VM, the greeter accepted a certificate-verified LDAP login and an account in a Samba Active Directory test domain. Files ran as the enrolled student. Disabled accounts and denied access policies prevented login. A desktop application authenticated to a GSSAPI service as the AD student without another prompt. This test did not cover the school's domain or a Windows domain controller. A CIFS service ticket was issued but the test SMB client still requested a password. Verify each client separately. The [managed SMB mount](managed-install.md) uses its own credentials.

## Access policy and cleanup

The greeter can display the enrolled names without contacting the network. At sign-in the service checks the local databases, both directions of the NSS mapping, the home and shell, then runs the PAM authentication and account checks. It verifies the requested name and account mapping again before starting desktop services. Local users continue to use their existing PAM configuration. Directory password changes, expiration, availability and offline authentication are controlled by the provider. No new offline password database is created by FinnOS.

With `--session-kcm`, a new, uniquely identifiable SSSD KCM cache is removed as its owner when the desktop broker stops. The login service also attempts cleanup if account policy or startup prevents a session. It only targets a single numeric cache belonging to the requested UID and principal when the collection was empty before authentication. Existing, ambiguous or unrecognized collections and other cache backends stay under the provider's lifetime policy. This is best-effort cleanup. Configure appropriate ticket lifetimes and verify the school's own cache configuration.

To remove the roster while the machine is at the greeter, run `sudo python3 -I /usr/local/libexec/finn-school/finn-directory.py disable`. The tool preserves student homes, SSSD configuration, domain membership and the local PAM stack. Review data retention separately.
