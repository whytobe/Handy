"""Managed launcher for VISAI OpenSpeech (`speech-inference-server`).

Subcommands:
  prepare --model-repo <repo> --model-cache <dir>
  serve   --model-repo <repo> --model-cache <dir> --host 127.0.0.1 --port <port>
          --mode <decoder|ctc> [--decode <greedy|beam>] [--device cpu] [--precision fp32] [--no-auth]
"""

from __future__ import annotations

import argparse
import os
import sys
import threading

DEFAULT_MODEL_REPO = "VISAI-AI/visai-openspeech-offline-flash-preview"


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


def _fetch_hf_total_bytes(repo_id: str, token: str | None) -> int:
    try:
        from huggingface_hub import HfApi

        info = HfApi(token=token).model_info(repo_id, files_metadata=True)
        total = sum(
            int(s.size)
            for s in (info.siblings or [])
            if getattr(s, "size", None)
        )
        if total > 0:
            return total
    except Exception:
        pass
    return 0


def _measure_hf_local_dir(local_dir: str) -> int:
    total = 0
    if not os.path.isdir(local_dir):
        return 0
    for root, dirs, files in os.walk(local_dir):
        # Skip .cache under local_dir for completed files; measure .incomplete separately.
        if root == local_dir and ".cache" in dirs:
            dirs.remove(".cache")
        for fname in files:
            try:
                total += os.path.getsize(os.path.join(root, fname))
            except OSError:
                pass

    dl_cache = os.path.join(local_dir, ".cache", "huggingface", "download")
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
    from speech_server import models

    cache_dir = os.path.abspath(args.model_cache)
    local_dir = os.path.join(
        os.path.realpath(os.path.expanduser(cache_dir)),
        args.model_repo.replace("/", "@"),
    )
    token = os.environ.get("HF_TOKEN") or None
    total_bytes = _fetch_hf_total_bytes(args.model_repo, token)

    init_dl = _measure_hf_local_dir(local_dir)
    if total_bytes > 0:
        init_dl = min(init_dl, max(total_bytes - 1, 0))
    print(f"HANDY_PROGRESS {init_dl} {total_bytes}", flush=True)
    stop_event = threading.Event()

    def poll_progress() -> None:
        last_dl = init_dl
        while not stop_event.wait(0.25):
            dl = _measure_hf_local_dir(local_dir)
            if total_bytes > 0:
                dl = min(dl, max(total_bytes - 1, 0))
            if dl != last_dl:
                last_dl = dl
                print(f"HANDY_PROGRESS {dl} {total_bytes}", flush=True)

    poller = threading.Thread(target=poll_progress, daemon=True)
    poller.start()
    try:
        model_dir = models.download(args.model_repo, None, cache_dir)
    finally:
        stop_event.set()
        poller.join(timeout=1.0)

    final_total = max(total_bytes, _measure_hf_local_dir(local_dir))
    print(f"HANDY_PROGRESS {final_total} {final_total}", flush=True)
    print(model_dir, flush=True)


def cmd_serve(args: argparse.Namespace) -> None:
    start_stdin_watchdog()
    os.environ.setdefault("HF_HUB_DISABLE_XET", "1")

    from speech_server import cli, models

    cache_dir = os.path.abspath(args.model_cache)
    model_dir = models.download(args.model_repo, None, cache_dir)

    argv = [
        "serve",
        "--model",
        model_dir,
        "--device",
        args.device,
        "--precision",
        args.precision,
        "--host",
        args.host,
        "--port",
        str(args.port),
        "--mode",
        args.mode,
    ]
    # VISAI's CLI strictly rejects `--decode` when `decoder` is not among served modes.
    if args.mode == "decoder":
        argv.extend(["--decode", args.decode])
    if args.no_auth:
        argv.append("--no-auth")

    print(
        f"starting http://{args.host}:{args.port} repo={args.model_repo} mode={args.mode}",
        file=sys.stderr,
        flush=True,
    )
    cli.main(argv)


def main() -> None:
    parser = argparse.ArgumentParser(prog="visai_launcher.py")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_prep = sub.add_parser("prepare")
    p_prep.add_argument("--model-repo", default=DEFAULT_MODEL_REPO)
    p_prep.add_argument("--model-cache", required=True)

    p_serve = sub.add_parser("serve")
    p_serve.add_argument("--model-repo", default=DEFAULT_MODEL_REPO)
    p_serve.add_argument("--model-cache", required=True)
    p_serve.add_argument("--host", default="127.0.0.1")
    p_serve.add_argument("--port", type=int, required=True)
    p_serve.add_argument("--mode", choices=["decoder", "ctc"], default="decoder")
    p_serve.add_argument("--decode", choices=["greedy", "beam"], default="greedy")
    p_serve.add_argument("--device", choices=["cpu", "cuda"], default="cpu")
    p_serve.add_argument("--precision", choices=["fp32", "fp16", "int8"], default="fp32")
    p_serve.add_argument("--no-auth", action="store_true")

    args = parser.parse_args()
    if args.cmd == "prepare":
        cmd_prepare(args)
    else:
        cmd_serve(args)


if __name__ == "__main__":
    main()
