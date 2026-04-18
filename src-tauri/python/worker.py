#!/home/nelson/anaconda3/bin/python3
"""Persistent llama-cpp worker for the Tauri desktop app."""

from __future__ import annotations

import argparse
import json
import sys

from llama_cpp import Llama


def emit(payload: dict[str, object]) -> None:
    sys.stdout.write(json.dumps(payload) + "\n")
    sys.stdout.flush()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    args = parser.parse_args()

    try:
        llm = Llama(
            model_path=args.model,
            n_ctx=2048,
            n_threads=2,
            n_batch=256,
            use_mlock=True,
            verbose=False,
        )
    except Exception as exc:  # pragma: no cover - startup path
        emit({"ready": False, "detail": f"Failed to load model: {exc}"})
        return 1

    emit({"ready": True, "detail": "Gemma worker loaded"})

    for line in sys.stdin:
        raw = line.strip()
        if not raw:
            continue

        try:
            request = json.loads(raw)
            prompt = str(request.get("prompt", "")).strip()
            if not prompt:
                emit({"ok": False, "error": "Prompt cannot be empty"})
                continue

            output = llm(
                prompt,
                max_tokens=400,
                temperature=0.7,
                top_k=40,
                top_p=0.9,
                repeat_penalty=1.1,
                stop=["</s>", "Human:", "User:"],
                echo=False,
            )
            content = output["choices"][0]["text"].strip()
            emit({"ok": True, "content": content})
        except Exception as exc:  # pragma: no cover - request path
            emit({"ok": False, "error": str(exc)})

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
