"""Local HTTP bridge for Paxa PoopeyASR-50M (`paxalabs/paxa-poopeyasr-50m`).

Subcommands:
  prepare --weights <int8|bf16|fp32> --cache-dir <dir>
  serve   --host 127.0.0.1 --port <port> --weights <int8|bf16|fp32> [--cache-dir <dir>] [--no-auth]
"""

from __future__ import annotations

import argparse
import hmac
import io
import json
import os
import sys
import threading
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from math import gcd

REPO_ID = "paxalabs/paxa-poopeyasr-50m"
TARGET_SR = 16000
MAX_BODY_BYTES = 256 * 1024 * 1024
WEIGHT_FILES = {
    "int8": "model.int8.safetensors",
    "bf16": "model.bf16.safetensors",
    "fp32": "model.safetensors",
}


def start_stdin_watchdog() -> None:
    """Exit immediately if the parent process closes stdin (including crashes)."""

    def _watch() -> None:
        try:
            while sys.stdin.buffer.read(1):
                pass
        except OSError:
            pass
        os._exit(0)

    threading.Thread(target=_watch, name="stdin-watchdog", daemon=True).start()


def download_weights(weights: str, cache_dir: str) -> str:
    """Download config.json and the chosen weight file into cache_dir."""
    os.environ.setdefault("HF_HUB_DISABLE_XET", "1")
    from huggingface_hub import snapshot_download

    try:
        from huggingface_hub.errors import GatedRepoError, HfHubHTTPError
    except ImportError:
        from huggingface_hub.utils import GatedRepoError, HfHubHTTPError

    weight_file = WEIGHT_FILES[weights]
    os.makedirs(cache_dir, exist_ok=True)
    token = os.environ.get("HF_TOKEN") or None

    try:
        return snapshot_download(
            repo_id=REPO_ID,
            allow_patterns=["config.json", weight_file],
            local_dir=cache_dir,
            token=token,
        )
    except GatedRepoError:
        print(
            f"Access to {REPO_ID} requires accepting its license terms at "
            f"https://huggingface.co/{REPO_ID} and authenticating via "
            "`hf auth login` or setting a Hugging Face token in Handy's Sidecar Settings.",
            file=sys.stderr,
            flush=True,
        )
        raise SystemExit(2)
    except HfHubHTTPError as exc:
        code = getattr(getattr(exc, "response", None), "status_code", None)
        if code in (401, 403):
            print(
                f"Hugging Face denied access to {REPO_ID} (HTTP {code}). "
                f"Accept the terms at https://huggingface.co/{REPO_ID} and run "
                "`hf auth login` or set a Hugging Face token in Handy's Sidecar Settings.",
                file=sys.stderr,
                flush=True,
            )
            raise SystemExit(2)
        raise


def has_cached_weights(cache_dir: str | None, weights: str) -> bool:
    if not cache_dir:
        return False
    return os.path.isfile(os.path.join(cache_dir, "config.json")) and os.path.isfile(
        os.path.join(cache_dir, WEIGHT_FILES[weights])
    )


def decode_audio_bytes(body: bytes):
    """Decode WAV/FLAC/OGG bytes in memory into 16 kHz mono float32 samples."""
    import numpy as np
    import soundfile as sf
    from scipy.signal import resample_poly

    wav, sr = sf.read(io.BytesIO(body), dtype="float32", always_2d=True)
    mono = wav.mean(axis=1)
    if sr != TARGET_SR:
        factor = gcd(sr, TARGET_SR)
        mono = resample_poly(mono, TARGET_SR // factor, sr // factor).astype(np.float32)
    return np.ascontiguousarray(mono, dtype=np.float32)


def _fetch_poopey_total_bytes(weight_file: str, token: str | None) -> int:
    fallback = 56_905_189 if weight_file == "model.int8.safetensors" else 101_000_000
    try:
        from huggingface_hub import HfApi

        info = HfApi(token=token).model_info(REPO_ID, files_metadata=True)
        targets = {"config.json", weight_file}
        total = sum(
            int(s.size)
            for s in (info.siblings or [])
            if getattr(s, "rfilename", None) in targets and getattr(s, "size", None)
        )
        if total > 0:
            return total
    except Exception:
        pass
    return fallback


def _measure_poopey_downloaded(cache_dir: str, weight_file: str) -> int:
    total = 0
    for name in ("config.json", weight_file):
        p = os.path.join(cache_dir, name)
        try:
            if os.path.isfile(p):
                total += os.path.getsize(p)
        except OSError:
            pass

    dl_cache = os.path.join(cache_dir, ".cache", "huggingface", "download")
    if os.path.isdir(dl_cache):
        for root, _, files in os.walk(dl_cache):
            for fname in files:
                if fname.endswith(".incomplete"):
                    try:
                        total += os.path.getsize(os.path.join(root, fname))
                    except OSError:
                        pass
    return total


def cmd_prepare(args: argparse.Namespace) -> None:
    import threading

    os.environ.setdefault("HF_HUB_DISABLE_XET", "1")
    cache_dir = os.path.abspath(args.cache_dir)
    weight_file = WEIGHT_FILES[args.weights]
    token = os.environ.get("HF_TOKEN") or None
    total_bytes = _fetch_poopey_total_bytes(weight_file, token)

    init_dl = _measure_poopey_downloaded(cache_dir, weight_file)
    if total_bytes > 0:
        init_dl = min(init_dl, max(total_bytes - 1, 0))
    print(f"HANDY_PROGRESS {init_dl} {total_bytes}", flush=True)
    stop_event = threading.Event()

    def poll_progress() -> None:
        last_dl = init_dl
        while not stop_event.wait(0.25):
            dl = _measure_poopey_downloaded(cache_dir, weight_file)
            if total_bytes > 0:
                dl = min(dl, max(total_bytes - 1, 0))
            if dl != last_dl:
                last_dl = dl
                print(f"HANDY_PROGRESS {dl} {total_bytes}", flush=True)

    poller = threading.Thread(target=poll_progress, daemon=True)
    poller.start()
    try:
        path = download_weights(args.weights, cache_dir)
    finally:
        stop_event.set()
        poller.join(timeout=1.0)

    final_total = max(total_bytes, _measure_poopey_downloaded(cache_dir, weight_file))
    print(f"HANDY_PROGRESS {final_total} {final_total}", flush=True)
    print(path, flush=True)


def cmd_serve(args: argparse.Namespace) -> None:
    start_stdin_watchdog()

    import poopeyasr

    cache_dir = os.path.abspath(args.cache_dir) if args.cache_dir else None
    if cache_dir and not has_cached_weights(cache_dir, args.weights):
        download_weights(args.weights, cache_dir)

    model_arg = cache_dir if has_cached_weights(cache_dir, args.weights) else REPO_ID
    recognizer = poopeyasr.load(model_arg, weights=args.weights)
    infer_lock = threading.Lock()

    api_key = "" if args.no_auth else os.environ.get("SPEECH_API_KEY", "").strip()
    if not args.no_auth and not api_key:
        print("SPEECH_API_KEY must be set unless --no-auth is passed", file=sys.stderr, flush=True)
        raise SystemExit(2)

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, format: str, *msg_args: object) -> None:  # noqa: A002
            # Keep stdout/stderr quiet per transcription request (avoid logging audio/text).
            return

        def _send_json(self, status: int, payload: dict) -> None:
            raw = json.dumps(payload, ensure_ascii=False).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def _check_auth(self) -> bool:
            if not api_key:
                return True
            header = self.headers.get("Authorization", "")
            prefix = "Bearer "
            if not header.startswith(prefix):
                self._send_json(401, {"error": "unauthorized"})
                return False
            token = header[len(prefix) :].strip()
            if not hmac.compare_digest(token, api_key):
                self._send_json(401, {"error": "unauthorized"})
                return False
            return True

        def do_GET(self) -> None:  # noqa: N802
            parsed = urllib.parse.urlsplit(self.path)
            if parsed.path == "/health":
                self._send_json(
                    200,
                    {
                        "status": "ok",
                        "model": REPO_ID,
                        "weights": args.weights,
                    },
                )
                return
            self._send_json(404, {"error": "not found"})

        def do_POST(self) -> None:  # noqa: N802
            parsed = urllib.parse.urlsplit(self.path)
            if parsed.path != "/v1/transcribe":
                self._send_json(404, {"error": "not found"})
                return
            if not self._check_auth():
                return

            length_hdr = self.headers.get("Content-Length")
            if length_hdr is None:
                self._send_json(411, {"error": "Content-Length required"})
                return
            try:
                content_length = int(length_hdr)
            except ValueError:
                self._send_json(400, {"error": "invalid Content-Length"})
                return
            if content_length < 0:
                self._send_json(400, {"error": "invalid Content-Length"})
                return
            if content_length > MAX_BODY_BYTES:
                self._send_json(413, {"error": "too large"})
                return

            body = self.rfile.read(content_length)
            if len(body) != content_length:
                self._send_json(400, {"error": "incomplete request body"})
                return

            try:
                wav = decode_audio_bytes(body)
            except Exception as exc:  # noqa: BLE001
                self._send_json(400, {"error": f"invalid audio: {exc}"})
                return

            audio_seconds = round(float(len(wav)) / TARGET_SR, 4)
            query = urllib.parse.parse_qs(parsed.query, keep_blank_values=False)
            boost_words = [w.strip() for w in query.get("word_boost", []) if w.strip()]

            started = time.monotonic()
            try:
                with infer_lock:
                    if boost_words:
                        try:
                            result = recognizer.transcribe(wav, boost=boost_words)
                        except (ValueError, RuntimeError) as exc:
                            print(
                                f"poopeyasr word_boost fallback ({type(exc).__name__}): {exc}",
                                file=sys.stderr,
                                flush=True,
                            )
                            result = recognizer.transcribe(wav)
                    else:
                        result = recognizer.transcribe(wav)
            except Exception as exc:  # noqa: BLE001
                self._send_json(500, {"error": f"transcription failed: {exc}"})
                return

            elapsed = round(time.monotonic() - started, 4)
            text = (result or {}).get("text") or ""
            self._send_json(
                200,
                {
                    "text": text,
                    "audio_seconds": audio_seconds,
                    "seconds": elapsed,
                },
            )

    server = ThreadingHTTPServer((args.host, args.port), Handler)
    server.daemon_threads = True
    print(
        f"ready http://{args.host}:{args.port} model={REPO_ID} weights={args.weights}",
        file=sys.stderr,
        flush=True,
    )
    server.serve_forever()


def main() -> None:
    parser = argparse.ArgumentParser(prog="poopeyasr_server.py")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_prep = sub.add_parser("prepare")
    p_prep.add_argument("--weights", choices=sorted(WEIGHT_FILES), default="int8")
    p_prep.add_argument("--cache-dir", required=True)

    p_serve = sub.add_parser("serve")
    p_serve.add_argument("--host", default="127.0.0.1")
    p_serve.add_argument("--port", type=int, required=True)
    p_serve.add_argument("--weights", choices=sorted(WEIGHT_FILES), default="int8")
    p_serve.add_argument("--cache-dir", default=None)
    p_serve.add_argument("--no-auth", action="store_true")

    args = parser.parse_args()
    if args.cmd == "prepare":
        cmd_prepare(args)
    else:
        cmd_serve(args)


if __name__ == "__main__":
    main()
