#!/usr/bin/env python3
"""cian の AI の補助プログラムである。1回の起動で1件の依頼を標準入力の JSON から読み、答えを JSON で出力する。

`--check` は通信せずに、認証の方式に要るパッケージを読み込めるかだけを確かめる。
"""
import base64
import json
import os
import sys


def read_request():
    raw = sys.stdin.read()
    return json.loads(raw) if raw.strip() else {}


def emit(obj):
    sys.stdout.write(json.dumps(obj, ensure_ascii=False))
    sys.stdout.flush()


def build_client(req):
    """依頼の認証方式に合う、OpenAI 互換のクライアントを返す。
    broker のクライアントは、crmaine の _get_client と同じ手順で作る。"""
    auth = req.get("auth_mode", "broker")
    endpoint = req.get("endpoint", "")
    api_version = req.get("api_version", "2025-04-01-preview")
    api_key = req.get("api_key", "")
    api_base_url = req.get("api_base_url", "")

    if auth == "broker":
        try:
            import win32gui  # 無くてもよい。認証のダイアログの親ウィンドウを指定するために使う
            parent_hwnd = win32gui.GetForegroundWindow()
        except Exception:
            parent_hwnd = 0
        from azure.identity.broker import InteractiveBrowserBrokerCredential
        from azure.identity import get_bearer_token_provider

        credential = InteractiveBrowserBrokerCredential(
            parent_window_handle=parent_hwnd,
            use_default_broker_account=True,
        )
        scope = "https://cognitiveservices.azure.com/.default"
        # api_base_url を設定した場合、broker のトークンを API キーとして渡し、OpenAI 互換のゲートウェイへ接続する。
        # ゲートウェイ（APIM など）は Azure の /openai/deployments/... のパスを使わないためである。
        if api_base_url:
            from openai import OpenAI
            token = credential.get_token(scope).token
            return OpenAI(api_key=token, base_url=api_base_url)
        from openai import AzureOpenAI
        return AzureOpenAI(
            api_version=api_version,
            azure_endpoint=endpoint,
            azure_ad_token_provider=get_bearer_token_provider(credential, scope),
        )

    if auth == "apikey":
        from openai import OpenAI, AzureOpenAI
        if api_base_url:
            return OpenAI(api_key=api_key or "ollama", base_url=api_base_url)
        if endpoint:
            return AzureOpenAI(api_key=api_key, azure_endpoint=endpoint, api_version=api_version)
        return OpenAI(api_key=api_key)

    raise ValueError(f"unknown auth_mode: {auth}")


# `claude -p` の1回の呼び出しを待つ時間の上限（秒）である。上限が無いと、
# CLI が終了しない場合に画面の「考えています…」が消えなくなるためである。
CLI_SECONDS = 120


def cli_exe():
    """Claude CLI の実行ファイルのパスを返す。見つからなければ None を返す。"""
    import shutil

    return shutil.which("claude")


def cli_model(model):
    """CLI に渡す `--model` を返す。Claude のモデル名でなければ None を返し、CLI に選ばせる。
    cian の既定のモデル名は Azure のもの（`gpt-5-mini`）で、CLI に渡すと失敗するためである。"""
    m = (model or "").strip()
    if m in ("sonnet", "opus", "haiku") or m.startswith("claude"):
        return m
    return None


def ask_cli(req, messages):
    """会話を1つのプロンプトにまとめて Claude CLI に渡し、答えの文字列を返す。
    ツールを止め、一時ディレクトリで実行する。CLI がファイルを読んだりコマンドを実行したりしないためである。"""
    import subprocess
    import tempfile

    exe = cli_exe()
    if exe is None:
        raise RuntimeError("claude が見つかりません（Claude CLI をインストールしてください）")
    if req.get("images"):
        # ツールを止めた CLI は画像のファイルを開けないため、画像付きの依頼はエラーにする。
        raise RuntimeError("認証方式が cli の場合は、画像を送れません（apikey か broker を使ってください）")

    system = "\n\n".join(m["content"] for m in messages if m.get("role") == "system")
    turns = [m for m in messages if m.get("role") in ("user", "assistant")]
    if len(turns) <= 1:
        prompt = turns[-1]["content"] if turns else ""
    else:
        # 発言が2つ以上ある場合だけ、User と Assistant の名前を付ける。
        named = ["{}: {}".format("User" if m["role"] == "user" else "Assistant", m["content"])
                 for m in turns]
        prompt = "\n\n".join(named)

    cmd = [exe, "-p", "--output-format", "text", "--tools", ""]
    if system:
        cmd += ["--system-prompt", system]
    model = cli_model(req.get("model"))
    if model:
        cmd += ["--model", model]
    with tempfile.TemporaryDirectory(prefix="cian-cli-") as neutral:
        out = subprocess.run(cmd, input=prompt, capture_output=True, text=True,
                             timeout=CLI_SECONDS, cwd=neutral)
    if out.returncode != 0:
        why = (out.stderr or out.stdout or "").strip().splitlines()
        raise RuntimeError("claude が失敗しました: " + (why[0] if why else f"終了コード {out.returncode}"))
    return (out.stdout or "").strip()


def do_check(auth):
    """認証方式に要るパッケージを読み込めるかを、通信せずに確かめる。"""
    if auth == "mock":
        return
    if auth == "cli":
        if cli_exe() is None:
            raise RuntimeError("claude が PATH にありません")
        return
    import openai  # noqa: F401
    if auth == "broker":
        import azure.identity  # noqa: F401
        import azure.identity.broker  # noqa: F401


def main():
    if "--check" in sys.argv:
        # 認証方式は `--check <mode>` で受け取る。指定が無ければ broker を使う。
        auth = "broker"
        if "--check" in sys.argv:
            i = sys.argv.index("--check")
            if i + 1 < len(sys.argv):
                auth = sys.argv[i + 1]
        try:
            do_check(auth)
            emit({"ok": True, "pkgs": pkg_versions()})
            sys.exit(0)
        except Exception as e:  # noqa: BLE001
            emit({"ok": False, "error": f"{type(e).__name__}: {e}"})
            sys.exit(1)

    try:
        req = read_request()
        messages = req.get("messages", [])
        if req.get("auth_mode") == "mock":
            # mock は質問をそのまま返す。ネットワーク無しで cian の動作を試すために使う。
            last = messages[-1]["content"] if messages else ""
            # `+n` に、前の発言の数を表示する。会話の履歴が届いているかを、ネットワーク無しで確かめるためである。
            prior = sum(1 for m in messages if m.get("role") in ("user", "assistant")) - 1
            mark = f"[mock +{prior}]" if prior > 0 else "[mock]"
            emit({"ok": True, "content": f"{mark} {last}"})
            return
        if req.get("auth_mode") == "cli":
            emit({"ok": True, "content": ask_cli(req, messages)})
            return
        # 貼り付けた画像を、利用者の最後の発言に添付する。
        messages = attach_images(messages, req.get("images", []))
        client = build_client(req)
        model = req.get("model", "gpt-5-mini")
        resp = create_chat(client, model, messages, req.get("max_tokens") or 0)
        content = resp.choices[0].message.content or ""
        emit({"ok": True, "content": content})
    except Exception as e:  # noqa: BLE001
        emit({"ok": False, "error": describe_error(e, req)})
        sys.exit(1)


def attach_images(messages, image_paths):
    """手元の画像ファイルを data URI にして、利用者の最後の発言に添付する。
    画像が無ければ何もしない。画像を読めるモデル（GPT-4o や GPT-5 など）が必要である。"""
    if not image_paths:
        return messages
    mimes = {
        ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg",
        ".gif": "image/gif", ".webp": "image/webp", ".bmp": "image/bmp",
    }
    for m in reversed(messages):
        if m.get("role") != "user":
            continue
        text = m.get("content", "")
        content = [{"type": "text", "text": text if isinstance(text, str) else ""}]
        for p in image_paths:
            try:
                with open(p, "rb") as fh:
                    data = fh.read()
                ext = os.path.splitext(p)[1].lower()
                mime = mimes.get(ext, "image/png")
                uri = "data:%s;base64,%s" % (mime, base64.b64encode(data).decode("ascii"))
                content.append({"type": "image_url", "image_url": {"url": uri}})
            except Exception:  # noqa: BLE001
                pass
        m["content"] = content
        break
    return messages


def create_chat(client, model, messages, max_out):
    """答えを作らせる。出力の上限は `max_completion_tokens`、`max_tokens`、上限なしの順に試す。
    新しいモデルと古いモデルで、受け付ける引数の名前が違うためである。"""
    base = {"model": model, "messages": messages}
    if not max_out:
        return client.chat.completions.create(**base)
    try:
        return client.chat.completions.create(**base, max_completion_tokens=max_out)
    except Exception as e:  # noqa: BLE001
        if "max_completion_tokens" in str(e) or "max_tokens" in str(e):
            try:
                return client.chat.completions.create(**base, max_tokens=max_out)
            except Exception:  # noqa: BLE001
                return client.chat.completions.create(**base)
        raise


def pkg_versions():
    """openai と azure-identity-broker の版を返す。SDK の版が違うと Azure の URL が変わるため、エラーに添える。"""
    out = {}
    try:
        import openai
        out["openai"] = getattr(openai, "__version__", "?")
    except Exception:  # noqa: BLE001
        out["openai"] = "not importable"
    try:
        from importlib import metadata
        out["azure-identity-broker"] = metadata.version("azure-identity-broker")
    except Exception:  # noqa: BLE001
        pass
    return out


def describe_error(e, req):
    """HTTP のエラーに、接続した URL・モデル（デプロイ名）・api-version を添えた文を返す。
    Azure ではモデル名が URL のパスに入り、名前を誤ると 404 になる。利用者が、動作する設定と比べられるようにするためである。"""
    base = f"{type(e).__name__}: {e}"
    url = None
    # openai 1.0 以降のエラーは、httpx の応答を `response` に持ち、応答から依頼の URL を取り出せる。
    resp = getattr(e, "response", None)
    if resp is not None:
        try:
            url = str(resp.request.url)
        except Exception:  # noqa: BLE001
            url = None
    bits = [base]
    if url:
        bits.append(f"url={url}")
    bits.append(f"model/deployment={req.get('model', '')!r}")
    bits.append(f"api_version={req.get('api_version', '')!r}")
    bits.append(f"endpoint={req.get('endpoint', '')!r}")
    vers = pkg_versions()
    bits.append("pkgs=" + ", ".join(f"{k} {v}" for k, v in vers.items()))
    hint = getattr(e, "status_code", None)
    if hint == 404:
        bits.append(
            "hint: 404 can also mean the openai SDK version builds a different "
            "Azure URL than your working client — match its openai version "
            "(point cian.ai{ python=... } at the same interpreter), or check the "
            "deployment name / api-version in cian.ai{ model=..., api_version=... }."
        )
    return "  |  ".join(bits)


if __name__ == "__main__":
    main()
