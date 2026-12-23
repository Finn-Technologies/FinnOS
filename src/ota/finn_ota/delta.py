"""Delta patching and decompression via zstd (--patch-from / -d)."""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tempfile
from typing import IO, Optional

from .download import _CHUNK_SIZE, sha256_file


class DeltaError(Exception):
    """Delta application or image decompression error."""


def _find_zstd() -> str:
    zstd_bin = shutil.which("zstd")
    if not zstd_bin:
        raise DeltaError("zstd binary not found in PATH")
    return zstd_bin


def _write_and_hash_stream(src: IO[bytes], tmp_out: str, limit: int | None = None) -> str:
    """Copy src to tmp_out in _CHUNK_SIZE blocks, hashing as we go, fsync, return SHA-256.

    Streaming decompression output through the writer+hasher avoids writing
    the image once and re-reading it whole just to verify the hash — one full
    disk traversal saved per update (the difference is minutes on an HDD).
    """
    hasher = hashlib.sha256()
    with open(tmp_out, "wb") as dst:
        while True:
            chunk = src.read(_CHUNK_SIZE)
            if not chunk:
                break
            if limit is not None and dst.tell() + len(chunk) > limit:
                raise DeltaError(f"uncompressed image exceeds the expected size of {limit} bytes")
            dst.write(chunk)
            hasher.update(chunk)
        dst.flush()
        os.fsync(dst.fileno())
    return hasher.hexdigest()


def _stream_zstd(cmd: list, tmp_out: str, failure: str, limit: int | None) -> str:
    # Let the child report an error even while we are reading its stdout.
    with tempfile.TemporaryFile() as errors, subprocess.Popen(
        cmd, stdout=subprocess.PIPE, stderr=errors
    ) as proc:
        assert proc.stdout is not None
        try:
            digest = _write_and_hash_stream(proc.stdout, tmp_out, limit)
        except BaseException:
            proc.kill()
            raise
        if proc.wait() != 0:
            errors.seek(0)
            stderr = errors.read(4096).decode("utf-8", "replace")
            raise DeltaError(f"{failure} (exit {proc.returncode}): {stderr.strip()}")
        return digest


def materialise_slot_image(
    artifact_path: str,
    output_image_path: str,
    artifact_meta: dict,
    base_slot_path: Optional[str] = None,
) -> str:
    """Produce a raw, SHA-256-verified slot image at output_image_path.

    Handles:
      - delta artifacts (zstd --patch-from=<base_slot_path>)
      - zstd-compressed full artifacts (zstd -d)
      - uncompressed raw .img artifacts
    Verifies uncompressed_sha256 and uncompressed_size when present.
    """
    os.makedirs(os.path.dirname(os.path.abspath(output_image_path)), exist_ok=True)
    tmp_out = output_image_path + ".tmp"
    if os.path.exists(tmp_out):
        os.remove(tmp_out)

    delta_from = artifact_meta.get("delta_from")
    compression = artifact_meta.get("compression")
    if compression is None:
        if delta_from is not None or artifact_path.endswith((".zst", ".zstd-delta")):
            compression = "zstd"
        else:
            compression = "none"

    try:
        # Every branch streams through the writer+hasher, so the SHA-256 below
        # is already computed — no second read pass over the image.
        expected_usz = artifact_meta.get("uncompressed_size")
        streamed_sha: Optional[str] = None
        if delta_from is not None:
            if not base_slot_path or not os.path.exists(base_slot_path):
                raise DeltaError(
                    f"delta artifact requires base slot {base_slot_path!r} (delta_from={delta_from})"
                )
            zstd_bin = _find_zstd()
            streamed_sha = _stream_zstd(
                [zstd_bin, "-d", "-q", "-c", "-f", f"--patch-from={base_slot_path}", artifact_path],
                tmp_out,
                "zstd delta patch failed",
                expected_usz,
            )
        elif compression == "zstd":
            zstd_bin = _find_zstd()
            streamed_sha = _stream_zstd(
                [zstd_bin, "-d", "-q", "-c", "-f", artifact_path],
                tmp_out,
                "zstd decompression failed",
                expected_usz,
            )
        elif compression == "none":
            with open(artifact_path, "rb") as src:
                streamed_sha = _write_and_hash_stream(src, tmp_out, expected_usz)
        else:
            raise DeltaError(f"unsupported compression type: {compression!r}")

        if expected_usz is not None:
            actual_usz = os.path.getsize(tmp_out)
            if actual_usz != expected_usz:
                raise DeltaError(
                    f"uncompressed image size mismatch: expected {expected_usz}, got {actual_usz}"
                )

        expected_usha = artifact_meta.get("uncompressed_sha256")
        if expected_usha is not None:
            actual_usha = (
                streamed_sha if streamed_sha is not None else sha256_file(tmp_out)
            ).lower()
            if actual_usha != expected_usha.lower():
                raise DeltaError(
                    f"uncompressed image sha256 mismatch: expected {expected_usha}, got {actual_usha}"
                )

        os.replace(tmp_out, output_image_path)
        return output_image_path
    except Exception:
        if os.path.exists(tmp_out):
            os.remove(tmp_out)
        raise
