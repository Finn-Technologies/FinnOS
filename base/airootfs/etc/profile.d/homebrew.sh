# Preinstalled Homebrew environment for FinnOS.
# Only activates for non-root users when Homebrew is present at its canonical
# Linux prefix, so root's PATH never trusts a user-writable prefix and a build
# staged without Homebrew never exports stale paths.
if [ "$(id -u)" -ne 0 ] && [ -x /home/linuxbrew/.linuxbrew/bin/brew ]; then
    case ":${PATH:-}:" in
        *:/home/linuxbrew/.linuxbrew/bin:*) ;;
        *)
            if [ -n "${ZSH_VERSION:-}" ]; then
                eval "$(/home/linuxbrew/.linuxbrew/bin/brew shellenv zsh)"
            elif [ -n "${BASH_VERSION:-}" ]; then
                eval "$(/home/linuxbrew/.linuxbrew/bin/brew shellenv bash)"
            else
                eval "$(/home/linuxbrew/.linuxbrew/bin/brew shellenv sh)"
            fi
            ;;
    esac
fi
