// APK signature verification for finn-android: APK Signature Scheme v2
// (signing-block digests and RSA/ECDSA signature over the signed data,
// verified against the signer's X.509 certificate) and the v1
// META-INF/MANIFEST.MF digest chain. Clean-room: SHA-256, DER parsing and
// big-integer RSA/ECDSA-P256 verification are implemented here, no OpenSSL
// link dependency.
//
// An APK with no signature block and no META-INF signature is reported as
// unsigned (scheme "none"), never as verified. A v2 block whose recomputed
// content digests differ from the signed digests is a hard failure.

#ifndef FINN_ANDROID_APK_SIGNATURE_HPP
#define FINN_ANDROID_APK_SIGNATURE_HPP

#include <array>
#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace finn::android {

std::array<std::uint8_t, 32> sha256_digest(const std::uint8_t* data, std::size_t size);
std::string sha256_hex(const std::uint8_t* data, std::size_t size);

struct ApkSignatureInfo {
    bool present_v2 = false;
    bool present_v1 = false;
    bool v2_digests_checked = false;    // a SHA-256 digest entry was recomputed
    bool v2_digests_match = false;      // recomputed content digests == signed digests
    bool v2_signature_verified = false; // RSA/ECDSA over signed data checks out
    bool v2_signature_failed = false;   // cryptographic check ran and FAILED
    bool v1_digests_verified = false;   // MANIFEST.MF + CERT.SF digest chain consistent
    std::string scheme;                 // "v2", "v1", "v1+v2", "none", "invalid"
    std::vector<std::string> signer_fingerprints_sha256;  // hex SHA-256 of cert DER
    std::vector<std::uint8_t> signer_cert_der;            // first signer's certificate
    std::vector<std::string> warnings;
    std::string error;

    bool verified() const { return v2_signature_verified || v1_digests_verified; }
    // Tampered: signature structure exists and verification positively
    // failed (digest mismatch against a checked digest, a failed RSA/ECDSA
    // signature, or a broken v1 digest chain). Merely unverifiable
    // algorithms (SHA-512/PSS) are NOT tampering.
    bool tampered() const {
        return (present_v2 &&
                ((v2_digests_checked && !v2_digests_match) || v2_signature_failed)) ||
               (present_v1 && has_v1_pair_ && !v1_digests_verified);
    }
    bool has_v1_pair_ = false;  // MANIFEST.MF + .SF both present (internal)
};

// Verifies the signature of the APK at `path` (whole file is read; refused
// above 1 GiB). Never mutates anything.
ApkSignatureInfo verify_apk_signatures(const std::string& path);

}  // namespace finn::android

#endif  // FINN_ANDROID_APK_SIGNATURE_HPP
