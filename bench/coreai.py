"""Compare llama-server defaults with CoreAI worker settings on a local GGUF."""
import argparse
import json
import pathlib
import re
import secrets
import statistics
import subprocess
import tempfile
import time
import urllib.request


def measure(path, flags):
    with tempfile.TemporaryDirectory() as folder:
        token = secrets.token_hex(24)
        key = pathlib.Path(folder) / "key"
        key.write_text(token)
        start = time.monotonic()
        command = ["llama-server", "--model", path, "--ctx-size", "4096",
                   "--host", "127.0.0.1", "--port", "0", "--no-webui",
                   "--api-key-file", str(key), *flags]
        with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              text=True, errors="replace") as worker:
            try:
                for line in worker.stdout:
                    match = re.search(r"listening on http://127\.0\.0\.1:(\d+)", line)
                    if match:
                        break
                else:
                    raise RuntimeError("Model did not start")
                ready = time.monotonic() - start
                url = "http://127.0.0.1:" + match[1] + "/completion"
                rates = []
                for i in range(6):
                    body = json.dumps(dict(prompt="The story begins", n_predict=64,
                                           temperature=0, ignore_eos=True, cache_prompt=False))
                    req = urllib.request.Request(url, data=body.encode(), headers={
                        "Content-Type": "application/json", "Authorization": "Bearer " + token})
                    with urllib.request.urlopen(req, timeout=180) as response:
                        timings = json.load(response)["timings"]
                    if i:
                        rates.append(timings["predicted_per_second"])
                return {"startup_seconds": ready, "median_tokens_s": statistics.median(rates)}
            finally:
                worker.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gguf")
    args = parser.parse_args()
    for label, flags in [("default", []), ("CoreAI", ["--parallel", "1", "--poll", "0", "--no-warmup"])]:
        print(label, measure(args.gguf, flags), flush=True)
