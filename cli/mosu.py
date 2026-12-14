#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
墨溯 CLI —— 微信本地数据命令行工具
全自有实现：无 dll、无授权检查、无网络请求。

用法:
    python cli/mosu.py status
    python cli/mosu.py sessions --limit 20
    python cli/mosu.py messages "张三" --limit 50 --type image
    python cli/mosu.py search 关键词 --limit 20
    python cli/mosu.py stats global | contacts | time | session <名> | keywords <名> | group <群>
    python cli/mosu.py export "张三"              # HTML（含图片/语音/视频）
    python cli/mosu.py export --all --output out    # 全量导出
    python cli/mosu.py moments --limit 10
    python cli/mosu.py report --year 2026
    python cli/mosu.py contacts | contacts info <名>
    python cli/mosu.py key get | test | set <hex>

全局选项:
    --db-path <dir>  微信账号目录（或 db_storage 的上一级）
    --key <hex>      手动指定 64 位数据库密钥
    --format <fmt>   json | jsonl | table | csv | markdown
    --limit <n>      条数限制
    --quiet          不打印过程日志
    --refresh        忽略缓存，重新解密
"""
from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from core.dataset import (  # noqa: E402
    Dataset, KEYVAULT, LEGACY_VAULT, load_keyvault, load_key_hex, find_user_dir,
    parse_time, save_keyvault, load_accounts, resolve_account, save_accounts,
)
from core.formatters import emit, fmt_time  # noqa: E402


# ---------------------------------------------------------------- 工具
def save_config(patch: dict) -> dict:
    """写入墨溯自己的密钥库（~/.mosu/config.json）。"""
    data = load_keyvault()
    data.update(patch)
    save_keyvault(data)
    return data


def not_implemented(name: str, note: str = "") -> None:
    print(json.dumps({"error": "NOT_IMPLEMENTED", "command": name, "note": note},
                     ensure_ascii=False, indent=2))


def count_db_files(ds: Dataset) -> int:
    n = 0
    for p in ds.db_root.rglob("*.db"):
        if p.name.endswith(("-wal", "-shm")):
            continue
        n += 1
    return n


# ---------------------------------------------------------------- status
def cmd_status(args, ds: Dataset):
    from core.sqlcipher4 import verify_password
    from core.dataset import load_accounts
    accounts, current = load_accounts()
    info = {
        "configured": bool(ds.key_hex),
        "configPath": str(KEYVAULT),
        "account": ds.account_name,
        "accountCount": len(accounts),
        "dataDir": str(ds.user_dir),
        "dbPath": str(ds.db_root),
        "wxid": ds.self_username(),
        "databaseFiles": count_db_files(ds),
        "cacheDir": str(ROOT / ".cache"),
    }
    conn = {"attempted": True, "ok": False}
    try:
        src = ds.db_root / "session/session.db"
        ok, detail = verify_password(ds.key, str(src))
        conn["keyValid"] = ok
        if ok:
            n = len(ds.sessions())
            conn.update({"ok": True, "sessionCount": n,
                         "contactCount": len(ds.contacts())})
        else:
            conn["error"] = "密钥 HMAC 校验失败"
    except Exception as e:
        conn["error"] = str(e)[:120]
    info["connection"] = conn
    if args.format == "table":
        print("\n  墨溯 · 运行状态")
        print("  " + "-" * 60)
        print(f"  配置文件 : {info['configPath']}  ({'已配置' if info['configured'] else '未配置'})")
        print(f"  数据目录 : {info['dataDir']}")
        print(f"  数据库   : {info['dbPath']}（{info['databaseFiles']} 个 .db）")
        print(f"  本机 wxid: {info['wxid']}")
        print(f"  密钥校验 : {'✅ 通过' if conn.get('keyValid') else '❌ 失败'}")
        if conn.get("ok"):
            print(f"  会话数   : {conn['sessionCount']}   联系人: {conn['contactCount']}")
        elif conn.get("error"):
            print(f"  连接错误 : {conn['error']}")
        print()
    else:
        emit(info, args.format)


# ---------------------------------------------------------------- models
def _print_model_catalog_table(cat: dict) -> None:
    """模型目录的 table 输出：按家族分组，带三态与「当前」标记。

    为什么自己画而不是走 emit()：目录是**两层结构**（家族 → 模型），
    emit() 的表格渲染是单层 list[dict]，塞不下这个层级。
    """
    cur = cat.get("current") or {}
    eps = cat.get("endpoints") or []
    pats = cat.get("enabledPatterns") or []
    print("\n  墨溯 · 模型目录")
    print(f"  当前模型 : {cur.get('model') or '（未配置）'}")
    print(f"  当前地址 : {cur.get('baseUrl') or '（无）'}")
    print(f"  端点     : {len(eps)} 个 · 模型 {cat.get('totalModels', 0)} 个"
          f"（可用 {cat.get('availableModels', 0)} 个）")
    print(f"  启用名单 : {'、'.join(pats) if pats else '（全部启用）'}")
    act = cat.get("active") or {}
    for fam in cat.get("families") or []:
        models = fam.get("models") or []
        if not models:
            continue
        print(f"\n  [{fam.get('badge')}] {fam.get('label')}"
              f"  {fam.get('count', 0)}/{fam.get('modelCount', 0)} 可用")
        for m in models:
            mark = "✓" if m.get("available") else "·"
            here = ""
            if (act.get("endpointId") == m.get("providerId")
                    and act.get("modelId") == m.get("modelId")):
                here = "  ← 当前"
            print(f"    {mark} {m.get('modelId')}  [{m.get('stateLabel')}]"
                  f"  ({m.get('providerName')}){here}")
    print()


def cmd_models(args, ds):
    """模型目录（CLI 侧）——GUI 那套模型选择器的等价命令行入口。

    迭代 13 补：迭代 6 只做了 GUI 入口，CLI 侧一个命令都没有。
    于是「写脚本 / 跑 CI / 用派活通道调模型」这些非 GUI 场景
    既看不见当前在用哪个模型，也切不了模型——
    GUI 能干的事 CLI 干不了，等于把能力锁在鼠标后面。

    子命令：
        list                          目录总览（家族分组 + 三态 + 当前模型）
        endpoints                     端点列表
        use <端点ID> <模型ID>         切换活跃端点与模型
        enabled --pattern <规则>     设启用名单（可重复）
        enabled --show                只看当前名单，不改
        enabled --all                 清空名单 = 全部启用
        probe --base-url <地址>       探测端点支持的模型
        endpoint add <端点ID>         新增/更新端点
        endpoint rm <端点ID>          删除端点
    """
    from core.llmconfig import (
        delete_endpoint, load_endpoints, load_model_catalog,
        save_endpoint, set_active, set_enabled_models,
    )

    sub = getattr(args, "models_cmd", None) or "list"
    arg1 = (getattr(args, "arg1", "") or "").strip()
    arg2 = (getattr(args, "arg2", "") or "").strip()

    # ------------------------------------------------------------ list
    if sub == "list":
        cat = load_model_catalog()
        if args.format == "table":
            _print_model_catalog_table(cat)
        else:
            emit(cat, args.format, raw=cat)
        return

    # ------------------------------------------------------------ endpoints
    if sub == "endpoints":
        eps = load_endpoints()
        if args.format == "table":
            print()
            if not eps:
                print("  还没有配置任何端点。用 mosu models endpoint add 添加。\n")
                return
            for e in eps:
                print(f"  {e.get('id')}  {e.get('label') or e.get('id')}")
                print(f"    地址 : {e.get('baseUrl') or '—'}")
                print(f"    Key  : {'已配置' if e.get('apiKey') else '未配置'}")
                print(f"    模型 : {'、'.join(e.get('models') or []) or '—'}")
            print()
        else:
            emit(eps, args.format, raw={"endpoints": eps, "count": len(eps)})
        return

    # ------------------------------------------------------------ use
    if sub == "use":
        eid, mid = arg1, arg2
        if not eid or not mid:
            raise ValueError("用法: mosu models use <端点ID> <模型ID>")
        # set_active 找不到端点会抛 ValueError → main 接住后 sys.exit，
        # 用户看到一行干净的中文提示，而不是一整段 traceback。
        res = set_active(eid, mid)
        cat = load_model_catalog()
        if args.format == "table":
            print(f"\n  ✅ 已切换：{res.get('modelId')}  （端点 {res.get('endpointId')}）")
            print(f"     地址：{cat.get('current', {}).get('baseUrl')}\n")
        else:
            emit({**res, "catalog": cat}, args.format,
                 raw={**res, "catalog": cat})
        return

    # ------------------------------------------------------------ enabled
    if sub == "enabled":
        if getattr(args, "show", False):
            cat = load_model_catalog()
            pats = cat.get("enabledPatterns") or []
            if args.format == "table":
                print()
                if pats:
                    for p in pats:
                        print(f"  {p}")
                else:
                    print("  （全部启用）")
                print()
            else:
                emit({"patterns": pats}, args.format, raw={"patterns": pats})
            return
        pats = [str(p).strip() for p in (getattr(args, "patterns", None) or [])
                if str(p).strip()]
        if getattr(args, "enable_all", False):
            # --all 是**显式**的清空动作。
            pats = []
        elif not pats:
            # 既没给规则、也没给 --all → **只读**，不改配置。
            #
            # 为什么不能「不带参数 = 清空」：那意味着敲一次命令就抹掉名单，
            # 而用户大概率只是想看看当前有哪些规则。
            # 破坏性操作必须显式（--all），跟 GUI 里「全部启用」是一个按钮、
            # 不可能误触的设计对齐。
            if args.format == "table":
                cur = load_model_catalog()
                cur_pats = cur.get("enabledPatterns") or []
                print()
                if cur_pats:
                    for p in cur_pats:
                        print(f"  {p}")
                else:
                    print("  （全部启用）")
                print()
            else:
                cur = load_model_catalog()
                emit({"patterns": cur.get("enabledPatterns") or []},
                     args.format, raw={"patterns": cur.get("enabledPatterns") or []})
            return
        saved = set_enabled_models(pats)
        cat = load_model_catalog()
        if args.format == "table":
            print(f"\n  ✅ 启用名单已更新：{len(saved)} 条规则")
            for p in saved:
                print(f"     {p}")
            if not saved:
                print("     （空 = 全部启用）")
            print(f"     可用模型 {cat.get('availableModels', 0)}/"
                  f"{cat.get('totalModels', 0)}\n")
        else:
            emit({"patterns": saved, "catalog": cat}, args.format,
                 raw={"patterns": saved, "catalog": cat})
        return

    # ------------------------------------------------------------ probe
    if sub == "probe":
        from core.model_catalog import probe_models
        base = (getattr(args, "base_url", "") or "").strip()
        key = (getattr(args, "api_key", "") or "").strip()
        if not base:
            raise ValueError("用法: mosu models probe --base-url <地址> [--api-key KEY]")
        r = probe_models(base, key)
        if args.format == "table":
            print()
            if r.get("ok"):
                print(f"  ✅ 探测成功，{len(r.get('models') or [])} 个模型")
                for m in r.get("models") or []:
                    print(f"     {m}")
            else:
                print(f"  ❌ 探测失败：{r.get('error')}")
                if r.get("hint"):
                    print(f"     {r.get('hint')}")
            print()
        else:
            emit(r, args.format, raw=r)
        return

    # ------------------------------------------------------------ endpoint
    if sub == "endpoint":
        act = arg1
        eid = arg2
        if act == "add":
            models = [str(m).strip() for m in (getattr(args, "models", None) or [])
                      if str(m).strip()]
            ep = {
                "id": eid,
                "label": (getattr(args, "label", "") or "").strip() or eid,
                "baseUrl": (getattr(args, "base_url", "") or "").strip(),
                # Key 传空 = 不改动（首次新增则为空 = 端点状态「未配置」）。
                # 明文 Key 走命令行会留在 shell 历史里，所以文档推荐
                # 先 add 再用 GUI 填，或用环境变量注入。
                "apiKey": (getattr(args, "api_key", "") or "").strip(),
                "provider": (getattr(args, "provider", "") or "").strip(),
                "models": models,
            }
            if not eid:
                raise ValueError("用法: mosu models endpoint add <端点ID> "
                                 "--base-url <地址> [--api-key KEY] [--model M]...")
            if not ep["baseUrl"]:
                raise ValueError("用法: mosu models endpoint add <端点ID> "
                                 "--base-url <地址> [--api-key KEY] [--model M]...")
            eps = save_endpoint(ep)
            cat = load_model_catalog()
            if args.format == "table":
                print(f"\n  ✅ 端点已保存：{eid}（共 {len(eps)} 个端点）\n")
            else:
                emit({"saved": True, "endpoints": eps, "catalog": cat},
                     args.format, raw={"saved": True, "endpoints": eps,
                                       "catalog": cat})
            return
        if act == "rm":
            if not eid:
                raise ValueError("用法: mosu models endpoint rm <端点ID>")
            eps = delete_endpoint(eid)
            cat = load_model_catalog()
            if args.format == "table":
                print(f"\n  ✅ 端点已删除：{eid}（剩余 {len(eps)} 个）\n")
            else:
                emit({"deleted": True, "endpoints": eps, "catalog": cat},
                     args.format, raw={"deleted": True, "endpoints": eps,
                                       "catalog": cat})
            return
        raise ValueError("用法: mosu models endpoint add|rm <端点ID>")

    not_implemented("models", f"子命令缺失: {sub}")


# ---------------------------------------------------------------- init / config
def cmd_init(args, ds: Dataset):
    patch = {}
    if args.db_path:
        patch["dbPath"] = str(args.db_path)
    if args.key:
        patch["keyHex"] = args.key.strip()
    if args.wxid:
        patch["wxid"] = args.wxid
    data = save_config(patch) if patch else load_keyvault()
    if args.format == "table":
        print("\n  墨溯 · 初始化")
        print(f"  配置文件 : {KEYVAULT}")
        print(f"  数据目录 : {ds.user_dir}")
        print(f"  密钥     : {'已写入' if patch.get('keyHex') else ('已存在' if data.get('keyHex') else '未配置')}")
        print("\n  下一步: mosu status  →  mosu sessions\n")
    else:
        emit({"configPath": str(KEYVAULT), "dataDir": str(ds.user_dir),
              "configured": bool(data.get("keyHex"))}, args.format)


def cmd_config(args, ds: Dataset):
    if args.config_cmd == "show":
        data = load_keyvault()
        safe = dict(data)
        if safe.get("keyHex"):
            k = safe["keyHex"]
            safe["keyHex"] = k[:8] + "*" * 48 + k[-8:]
        if args.format == "table":
            print(f"\n  配置文件: {KEYVAULT}\n")
            for k, v in safe.items():
                print(f"  {k:<16} {v}")
            print()
        else:
            emit(safe, args.format)
        return
    if args.config_cmd == "set":
        patch = {}
        if args.db_path:
            patch["dbPath"] = str(args.db_path)
        if args.key:
            patch["keyHex"] = args.key.strip()
        if args.wxid:
            patch["wxid"] = args.wxid
        if args.default_limit:
            patch["defaultLimit"] = args.default_limit
        if not patch:
            print("[!] 没有要设置的内容，例如 --db-path <dir>")
            return
        data = save_config(patch)
        emit({"saved": True, "config": {k: data.get(k) for k in patch}}, args.format)
        return
    not_implemented("config", "子命令缺失")


# ---------------------------------------------------------------- key
def cmd_key(args, ds: Dataset):
    if args.key_cmd == "get":
        k = ds.key_hex
        shown = k if args.full else k[:8] + "*" * 48 + k[-8:]
        src = KEYVAULT if KEYVAULT.exists() else (
            LEGACY_VAULT if LEGACY_VAULT.exists() else KEYVAULT)
        if args.format == "table":
            print(f"\n  当前密钥: {shown}\n  来源: {src}\n")
        else:
            emit({"keyHex": shown, "source": str(src)}, args.format)
        return
    if args.key_cmd == "test":
        from core.sqlcipher4 import verify_password
        src = ds.db_root / "session/session.db"
        ok, detail = verify_password(ds.key, str(src))
        out = {"validFormat": bool(re.fullmatch(r"[0-9a-fA-F]{64}", ds.key_hex)),
               "hmacOk": ok, "db": str(src), "salt": detail.get("salt")}
        if args.format == "table":
            print(f"\n  格式: {'✅ 64 位 hex' if out['validFormat'] else '❌ 不是 64 位 hex'}")
            print(f"  HMAC: {'✅ 通过（可解密）' if ok else '❌ 失败（密钥不匹配）'}")
            print(f"  库  : {src}\n")
        else:
            emit(out, args.format, raw=out)
        return
    if args.key_cmd == "find":
        # 只读内存扫描自动取密钥：新电脑上只要微信在跑就能用
        from core.keyfinder import find_db_key
        src = ds.db_root / "session/session.db"
        if not src.exists():
            sys.exit(f"[x] 找不到校验用数据库：{src}\n    先用 --db-path 指定微信账号目录（含 db_storage 的那一层）")

        last = {"stage": ""}

        def prog(stage, cur, tot, msg):
            if args.quiet:
                return
            if stage != last["stage"]:
                last["stage"] = stage
                print(f"  [{stage}] {msg}", flush=True)
            elif cur and tot and cur % 200 == 0:
                print(f"        {cur}/{tot}", flush=True)

        r = find_db_key(src, progress=prog)
        if not r.ok:
            out = {"ok": False, "stage": r.stage, "error": r.error, "hint": r.hint,
                   "candidates": r.candidates, "tried": r.tried,
                   "elapsed": round(r.elapsed, 2), "diagnostics": r.diagnostics}
            if args.format == "table":
                print(f"\n  [x] 自动获取失败（{r.stage}）：{r.error}")
                if r.hint:
                    print(f"      建议：{r.hint}")
                print(f"      候选 {r.candidates} 个 / 校验 {r.tried} 次 / 耗时 {r.elapsed:.1f}s\n")
            else:
                emit(out, args.format)
            return 1
        saved = False
        if not args.no_save:
            save_config({"keyHex": r.key_hex})
            saved = True
        masked = r.key_hex[:8] + "*" * 48 + r.key_hex[-8:]
        if args.format == "table":
            print(f"\n  ✅ 已获取数据库密钥：{masked}")
            print(f"     进程 {r.pid}  地址 0x{r.addr:x}  掩码 {r.mask_hex[:16]}…")
            print(f"     候选 {r.candidates} 个 / 校验 {r.tried} 次 / 耗时 {r.elapsed:.1f}s")
            print(f"     已写入密钥库：{KEYVAULT}\n")
        else:
            emit({"ok": True, "keyHex": masked, "saved": saved, "pid": r.pid,
                  "addr": hex(r.addr), "candidates": r.candidates, "tried": r.tried,
                  "elapsed": round(r.elapsed, 2)}, args.format)
        return 0
    if args.key_cmd == "set":
        k = args.hex.strip().lower()
        if not re.fullmatch(r"[0-9a-fA-F]{64}", k):
            sys.exit("[x] 密钥必须是 64 位十六进制字符串")
        save_config({"keyHex": k})
        from core.sqlcipher4 import verify_password
        src = ds.db_root / "session/session.db" if ds.db_root.exists() else None
        ok = verify_password(bytes.fromhex(k), str(src))[0] if src else None
        emit({"saved": True, "keyHex": k[:8] + "*" * 48 + k[-8:], "hmacOk": ok}, args.format)
        return
    if args.key_cmd == "migrate":
        # 把历史遗留的旧版密钥库迁到墨溯自己的库
        if not LEGACY_VAULT.exists():
            emit({"migrated": False, "note": f"没有发现旧密钥库 {LEGACY_VAULT}"}, args.format)
            return
        legacy = json.loads(LEGACY_VAULT.read_text(encoding="utf-8"))
        current = load_keyvault() if KEYVAULT.exists() else {}
        moved, skipped = [], []
        for k, v in legacy.items():
            if k in current and current[k] != v:
                skipped.append(k)          # 新库已有不同值，不覆盖
            else:
                current[k] = v
                moved.append(k)
        save_keyvault(current)
        out = {"migrated": True, "from": str(LEGACY_VAULT), "to": str(KEYVAULT),
               "movedKeys": moved, "skippedKeys": skipped,
               "note": "旧库未删除，确认墨溯工作正常后可手动删除"}
        emit(out, args.format, raw=out)
        return
    if args.key_cmd == "import-passphrase":
        # 微信 4.1.13+（尤其 Linux）的 key 是登录时现算的 32 字节 passphrase。
        # 墨溯只从可信来源（环境变量 / chatlog-keeper 缓存 / 显式 hex）读取并验真，
        # 不自行抓取、不联网、不写日志。抓取请用开源工具，见 core/linux_key.py。
        from core.linux_key import read_candidates, verify_passphrase

        accounts, current = load_accounts()
        src = ds.db_root / "session/session.db"

        candidates: list[tuple[str, str]] = []
        if args.hex:
            h = args.hex.strip().lower()
            if not re.fullmatch(r"[0-9a-fA-F]{64}", h):
                sys.exit("[x] passphrase 必须是 64 位十六进制字符串（32 字节）")
            candidates.append(("argument", h))
        else:
            candidates = read_candidates()
        if not candidates:
            sys.exit(
                "[x] 没找到 passphrase。任选其一：\n"
                "    - 显式给出：mosu key import-passphrase <64位hex>\n"
                "    - 环境变量：MOSU_WECHAT_PASSPHRASE=<64位hex>\n"
                "    - 先用 chatlog-keeper `extract-key --source wechat --method active` 抓取缓存"
            )

        chosen = None
        for source, cand in candidates:
            ok, _detail = verify_passphrase(cand, [str(src)] if src.exists() else [])
            if ok or not src.exists():
                chosen = (source, cand)
                break

        if chosen is None:
            emit({"ok": False, "error": "所有候选 passphrase 均未通过页 1 HMAC 验真",
                  "sources": [s for s, _ in candidates]}, args.format)
            return 1

        source, cand = chosen
        # 写入当前账号（多账号结构）；旧扁平结构仍用 save_config 兼容
        if current and current in accounts:
            accounts[current]["keyHex"] = cand
            accounts[current]["keyMode"] = "passphrase"
            save_accounts(accounts, current=current)
        else:
            save_config({"keyHex": cand, "keyMode": "passphrase"})

        masked = cand[:8] + "*" * 48 + cand[-8:]
        out = {"ok": True, "source": source, "keyHex": masked,
               "keyMode": "passphrase", "hmacOk": True,
               "savedTo": str(KEYVAULT)}
        if args.format == "table":
            print("\n  ✅ passphrase 已导入并通过页 1 HMAC 验真")
            print(f"     来源 : {source}")
            print(f"     密钥 : {masked}")
            print("     模式 : passphrase（微信 4.1.13+）")
            print(f"     已写 : {KEYVAULT}\n")
        else:
            emit(out, args.format, raw=out)
        return 0
    not_implemented("key", "可用: get | test | set | find | import-passphrase | migrate")


# ---------------------------------------------------------------- account（多账号）
def cmd_account(args, ds: Dataset):
    accounts, current = load_accounts()
    sub = args.account_cmd or "list"

    if sub == "list":
        if not accounts:
            print("\n  [i] 还没有任何账号，先 `mosu account add <名> --db-path <目录> --key <hex>`\n")
            return
        rows = []
        for name, acc in accounts.items():
            rows.append({
                "账号": name + (" ← 当前" if name == current else ""),
                "数据目录": str(acc.get("dbPath") or "—"),
                "密钥": (acc.get("keyHex") or "")[:8] + "…" if acc.get("keyHex") else "—",
                "图片密钥": "有" if acc.get("imgKeyHex") else "—",
            })
        if args.format == "table":
            print(f"\n  共 {len(accounts)} 个账号（配置 {KEYVAULT}）\n")
            for r in rows:
                print(f"  {r['账号']}")
                print(f"    目录: {r['数据目录']}  密钥: {r['密钥']}  图片密钥: {r['图片密钥']}")
            print()
        else:
            emit(rows, args.format, raw={"accounts": list(accounts), "current": current,
                                         "count": len(accounts)})
        return

    if sub == "current":
        emit({"current": current, "count": len(accounts)}, args.format,
             raw={"current": current, "count": len(accounts)})
        if args.format == "table":
            print(f"\n  当前账号: {current or '（未设置）'}\n")
        return

    if sub == "add":
        name = (args.name or "").strip()
        if not name:
            sys.exit("[x] 要给账号起个名，例如 wxid_xxxx")
        db_path = getattr(args, "db_path", None)
        key = getattr(args, "key", None)
        if not db_path and not key:
            sys.exit("[x] 至少给 --db-path 或 --key 之一")
        acc = dict(accounts.get(name) or {})
        acc["wxid"] = name
        if db_path:
            acc["dbPath"] = str(db_path)
        if key:
            k = key.strip().lower()
            if not re.fullmatch(r"[0-9a-fA-F]{64}", k):
                sys.exit("[x] 密钥必须是 64 位十六进制字符串")
            acc["keyHex"] = k
        img_key = getattr(args, "img_key", None)
        if img_key:
            acc["imgKeyHex"] = img_key.strip().lower()
        import time as _t
        acc["addedAt"] = _t.strftime("%Y-%m-%d %H:%M:%S")
        accounts[name] = acc
        if len(accounts) == 1 or getattr(args, "use", False):
            current = name                     # 第一个账号自动设为当前
        save_accounts(accounts, current=current)
        emit({"saved": True, "account": name, "current": current,
              "count": len(accounts)}, args.format,
             raw={"saved": True, "account": name, "current": current})
        if args.format == "table":
            print(f"\n  [✓] 账号「{name}」已保存"
                  f"（{'已设为当前' if current == name else f'当前仍是 {current}'}）\n")
        return

    if sub == "use":
        name = (args.name or "").strip()
        if name not in accounts:
            sys.exit(f"[x] 没有账号「{name}」，现有：{', '.join(accounts) or '（空）'}")
        save_accounts(accounts, current=name)
        emit({"current": name}, args.format, raw={"current": name})
        if args.format == "table":
            print(f"\n  [✓] 已切换到「{name}」\n")
        return

    if sub == "remove":
        name = (args.name or "").strip()
        if name not in accounts:
            sys.exit(f"[x] 没有账号「{name}」")
        del accounts[name]
        if current == name:
            current = next(iter(accounts), None)
        save_accounts(accounts, current=current)
        emit({"removed": name, "current": current, "count": len(accounts)}, args.format,
             raw={"removed": name, "current": current})
        if args.format == "table":
            print(f"\n  [✓] 已删除「{name}」，当前账号：{current or '（无）'}\n")
        return

    not_implemented("account", "可用: list | current | add | use | remove")


# ---------------------------------------------------------------- sessions
def cmd_sessions(args, ds: Dataset):
    ss = ds.sessions()
    if args.type:
        ss = [s for s in ss if s["type"] == args.type]
    total = len(ss)
    page = ss[args.offset:args.offset + args.limit]
    rows = [{
        "显示名": s["displayName"],
        "类型": {"private": "私聊", "group": "群聊", "mp": "公众号"}.get(s["type"], s["type"]),
        "消息数": s["messageCount"],
        "最后时间": fmt_time(s["lastTime"]),
        "摘要": (s["lastMessage"] or "")[:28],
        "wxid": s["sessionId"],
    } for s in page]
    emit(rows, args.format, meta={"total": total, "limit": args.limit,
                                  "offset": args.offset, "hasMore": total > args.offset + len(page)},
         raw=page)


# ---------------------------------------------------------------- messages
def cmd_messages(args, ds: Dataset):
    r = ds.messages(args.session, limit=args.limit, offset=args.offset,
                    from_ts=parse_time(getattr(args, "from")), to_ts=parse_time(args.to),
                    type_=args.type, direction=args.direction,
                    cursor=args.cursor, order=args.order)
    msgs = r["messages"]
    if args.format in ("json", "jsonl"):
        emit(r, args.format, meta={"total": len(msgs), "session": r["session"]["displayName"]})
        return
    rows = []
    for m in msgs:
        c = m["content"]
        if m["kind"] == "image":
            c = f"[图片] {m['imgMd5'] or ''}"
        elif m["kind"] == "voice":
            c = f"[语音 {m['voiceMs']}ms] {m['voiceText'] or ''}"
        elif m["kind"] == "video":
            c = "[视频]"
        elif m["kind"] == "file":
            c = f"[文件] {m['title'] or m['fileName'] or ''}"
        elif m["kind"] == "emoji":
            c = f"[表情] {c}"
        rows.append({
            "时间": fmt_time(m["createTime"]),
            "方向": "← 收" if m["direction"] == "in" else "发 →",
            "发送者": m["senderName"] or "",
            "类型": m["kind"],
            "内容": c,
        })
    emit(rows, args.format, meta={
        "session": r["session"]["displayName"], "total": r["session"]["messageCount"],
        "count": len(rows), "cursor": r["cursor"]},
         raw=r)


# ---------------------------------------------------------------- contacts
def cmd_contacts(args, ds: Dataset):
    if args.contact_cmd == "info":
        q = args.contact
        cons = ds.contacts()
        hit = cons.get(q)
        if not hit:
            cands = [v for k, v in cons.items()
                     if q.lower() in k.lower() or q in (v.get("remark") or "") or q in (v.get("nickname") or "")]
            if not cands:
                sys.exit(f"[x] 没找到联系人「{q}」")
            hit = cands[0]
        out = {
            "wxid": hit["wxid"],
            "displayName": ds.display_name(hit["wxid"]),
            "type": ds.contact_type(hit["wxid"]),
            "remark": hit["remark"],
            "nickname": hit["nickname"],
            "alias": hit["alias"],
            "avatarUrl": hit["avatarUrl"],
        }
        sessions = ds.find_sessions(hit["wxid"])
        if sessions:
            s = sessions[0]
            out["messageCount"] = s["messageCount"]
            out["lastTime"] = fmt_time(s["lastTime"])
        emit(out, args.format)
        return

    cons = list(ds.contacts().values())
    if args.type:
        cons = [c for c in cons if ds.contact_type(c["wxid"]) == args.type]
    if not getattr(args, "all_contacts", False):
        cons = [c for c in cons if (c.get("remark") or c.get("nickname") or "").strip()
                and not c["wxid"].endswith("@chatroom")]
    counts = {s["sessionId"]: s["messageCount"] for s in ds.sessions()}
    if getattr(args, "sort", "messages") == "name":
        cons.sort(key=lambda c: (c.get("remark") or c.get("nickname") or c["wxid"]).lower())
    else:
        cons.sort(key=lambda c: (-counts.get(c["wxid"], 0),
                                 (c.get("remark") or c.get("nickname") or c["wxid"]).lower()))
    total = len(cons)
    page = cons[args.offset:args.offset + args.limit]
    rows = [{
        "备注": c["remark"],
        "昵称": c["nickname"],
        "类型": {"friend": "好友", "group": "群聊", "mp": "公众号",
                "former_friend": "已删除", "other": "其他"}.get(ds.contact_type(c["wxid"]), "其他"),
        "消息数": counts.get(c["wxid"], 0),
        "wxid": c["wxid"],
    } for c in page]
    emit(rows, args.format, meta={"total": total, "limit": args.limit}, raw=page)


# ---------------------------------------------------------------- search
def cmd_search(args, ds: Dataset):
    r = ds.search(args.keyword, session=args.session, limit=args.limit,
                  from_ts=parse_time(getattr(args, "from")), to_ts=parse_time(args.to))
    if args.format in ("json", "jsonl"):
        emit(r, args.format, meta={"total": r["total"], "keyword": args.keyword})
        return
    rows = [{
        "时间": fmt_time(m["createTime"]),
        "会话": m["sessionName"],
        "方向": "←" if m["direction"] == "in" else "→",
        "内容": (m["content"] or "")[:60],
    } for m in r["messages"]]
    emit(rows, args.format, meta={"total": r["total"], "count": len(rows),
                                  "keyword": args.keyword}, raw=r)


# ---------------------------------------------------------------- stats
def cmd_stats(args, ds: Dataset):
    from core.analytics import Analytics
    an = Analytics(ds)
    t0 = time.time()

    if args.stats_cmd == "global":
        r = an.global_stats(parse_time(getattr(args, "from")), parse_time(args.to))
        if args.format == "table":
            print("\n  全局统计")
            print("  " + "-" * 52)
            print(f"  消息总数 : {r['totalMessages']}")
            print(f"  会话数   : {r['totalSessions']}    联系人: {r['totalContacts']}")
            print(f"  文本消息 : {r['textMessages']}    媒体消息: {r['mediaMessages']}")
            print(f"  时间范围 : {r['timeRange']['firstText']} ~ {r['timeRange']['lastText']}")
            print("  类型分布 :")
            for k, v in r["byType"].items():
                print(f"      {k:<10} {v}")
            print()
        else:
            emit(r, args.format)
        return

    if args.stats_cmd == "contacts":
        r = an.contact_stats(args.top)
        rows = [{"排名": i + 1, "联系人": c["displayName"], "类型": c["type"], "消息数": c["messageCount"],
                 "wxid": c["wxid"]} for i, c in enumerate(r["contacts"])]
        emit(rows, args.format, meta={"total": r["total"], "top": args.top}, raw=r)
        return

    if args.stats_cmd == "time":
        r = an.time_stats(args.by, session=args.session)
        emit(r["items"], args.format, meta={"by": args.by, "total": r["total"]}, raw=r)
        return

    if args.stats_cmd == "session":
        r = an.session_stats(args.session)
        if args.format == "table":
            s = r["session"]
            print(f"\n  {s['displayName']}（{s['sessionId']}）")
            print("  " + "-" * 52)
            print(f"  消息总数 : {r['totalMessages']}   文本: {r['textMessages']}  媒体: {r['mediaMessages']}")
            print(f"  发出/收到: {r['sentMessages']} / {r['receivedMessages']}")
            print(f"  活跃天数 : {r['activeDays']}")
            print(f"  时间范围 : {r['firstMessageText']} ~ {r['lastMessageText']}")
            print("  类型分布 : " + "  ".join(f"{k}={v}" for k, v in r["byType"].items()))
            print()
        else:
            emit(r, args.format)
        return

    if args.stats_cmd == "keywords":
        r = an.keyword_stats(args.session, args.top)
        rows = [{"排名": i + 1, "词": k["word"], "次数": k["count"]}
                for i, k in enumerate(r["keywords"])]
        emit(rows, args.format, meta={"scanned": r["scannedMessages"], "cost": f"{r['cost']}s"},
             raw=r)
        return

    if args.stats_cmd == "group":
        r = an.group_stats(args.group)
        if args.format == "table":
            print(f"\n  {r['session']['displayName']}")
            print(f"  消息总数 : {r['totalMessages']}   活跃成员: {r['activeMembers']}")
            print("  发言榜   :")
            for i, m in enumerate(r["topMembers"][:15], 1):
                print(f"    {i:>2}. {m['displayName'][:20]:<20} {m['messageCount']}"
                      + ("  (我)" if m["isSelf"] else ""))
            print()
        else:
            emit(r, args.format)
        return

    not_implemented("stats", "可用: global | contacts | time | session | keywords | group")


# ---------------------------------------------------------------- moments
def cmd_moments(args, ds: Dataset):
    from core.sns import Moments
    r = Moments(ds).entries(limit=args.limit, user=args.user,
                            from_ts=parse_time(getattr(args, "from")), to_ts=parse_time(args.to))
    if args.format in ("json", "jsonl"):
        emit(r, args.format)
        return
    if not r["entries"]:
        print(f"\n  [i] 没有朋友圈数据（{r['meta'].get('note','')}）\n")
        return
    rows = [{
        "时间": fmt_time(e["createTime"]),
        "作者": e["author"]["displayName"],
        "正文": (e["contentText"] or "")[:40],
        "图/视频": e["mediaCount"],
        "赞": e["likes"],
        "评论": e["comments"],
    } for e in r["entries"]]
    emit(rows, args.format, meta={"total": r["total"], "limit": args.limit}, raw=r)


# ---------------------------------------------------------------- report
def cmd_report(args, ds: Dataset):
    from core.analytics import Analytics
    r = Analytics(ds).report(year=args.year, all_time=args.all_time, session=args.session,
                             top_contacts=args.top_contacts, top_keywords=args.top_keywords)
    if args.format in ("json", "jsonl"):
        emit(r, args.format)
        return
    s = r["summary"]
    scope = {"year": f"{r['year']} 年度", "all": "全时间", "session": f"会话 {r['sessionId']}"}[r["scope"]]
    print(f"\n  {scope}报告")
    print("  " + "-" * 52)
    print(f"  消息总数 : {s['totalMessages']}")
    print(f"  发出/收到: {s['sentMessages']} / {s['receivedMessages']}")
    print(f"  活跃天数 : {s['activeDays']}")
    print(f"  首条消息 : {fmt_time(s['firstMessageTime'])}")
    print(f"  末条消息 : {fmt_time(s['lastMessageTime'])}")
    print("  联系榜   :")
    for i, c in enumerate(s["topContacts"][:10], 1):
        print(f"    {i:>2}. {c['displayName'][:20]:<20} {c['count']}")
    print("  关键词   : " + "  ".join(f"{k['word']}({k['count']})" for k in s["topKeywords"][:15]))
    hours = s["hourlyDistribution"]
    if hours:
        top = sorted(hours.items(), key=lambda x: -x[1])[:5]
        print("  活跃时段 : " + "  ".join(f"{h}点({c})" for h, c in top))
    print()


# ---------------------------------------------------------------- bot（数字分身服务）
def cmd_bot(args, ds: Dataset):
    from core.bot import BotService, run_server
    corpus = Path(args.corpus) if args.corpus else ROOT / "persona" / "corpus.jsonl"
    if not corpus.exists():
        sys.exit(f"[x] 语料不存在：{corpus}\n    先跑 `mosu persona --output persona/` 生成")
    sub = args.bot_cmd or "serve"
    if sub == "serve":
        print(f"  [i] 语料 {corpus}，启动 bot 服务…", file=sys.stderr)
        return run_server(corpus, port=args.port)
    if sub == "test":
        bot = BotService(corpus)
        q = " ".join(args.query) or "在吗"
        if args.dry:
            pv = bot.preview_prompt(q)
            print(json.dumps(pv, ensure_ascii=False, indent=2))
            return
        r = bot.chat(q)
        if args.format in ("json", "jsonl"):
            emit(r, args.format)
            return
        print(f"\n  问: {q}")
        print(f"  检索参考:")
        for c in r["retrieved"]:
            print(f"    [{c['session']}] {c['text'][:50]}")
        print(f"  回复: {r['reply']}")
        print(f"  校验: {'通过' if r['passed'] else '未过 ' + str(r['problems'])}"
              f"（{r['tries']} 次尝试，{r['cost']}s）\n")
        return
    not_implemented("bot", "可用: serve | test")


# ---------------------------------------------------------------- gui（本地 Web 控制台）
def cmd_gui(args, ds: Dataset):
    from core import task as tk
    from core import shortcut as sc
    if args.gui_cmd == "install":
        # 先建入口再注册常驻——用户装完就能在桌面上看到它
        sc.create_shortcut()
        return tk.install_task("MosuGui", "gui")
    if args.gui_cmd == "uninstall":
        sc.remove_shortcut()
        return tk.uninstall_task("MosuGui")
    if args.gui_cmd == "shortcut":
        return sc.create_shortcut()
    if args.gui_cmd == "unshortcut":
        return sc.remove_shortcut()
    if args.gui_cmd == "task":
        return tk.task_status("MosuGui")
    from gui.server import run_gui
    corpus = Path(args.corpus) if args.corpus else ROOT / "persona" / "corpus.jsonl"
    if not corpus.exists():
        sys.exit(f"[x] 语料不存在：{corpus}\n    先跑 `mosu persona --output persona/` 生成")
    return run_gui(corpus, port=args.port)


# ---------------------------------------------------------------- wechat（微信通道，自研）
def cmd_wechat(args, ds: Dataset):
    import core.wechat as wx
    sub = args.wechat_cmd or "status"
    if sub == "login":
        return wx.run_login()
    if sub == "status":
        return wx.run_status()
    if sub == "logout":
        return wx.run_logout()
    if sub == "install":
        return wx.run_install()
    if sub == "uninstall":
        return wx.run_uninstall()
    if sub == "task":
        return wx.run_task_status()
    if sub == "serve":
        corpus = Path(args.corpus) if args.corpus else ROOT / "persona" / "corpus.jsonl"
        if not corpus.exists():
            sys.exit(f"[x] 语料不存在：{corpus}\n"
                     f"    先跑 `mosu persona --output persona/` 生成")
        return wx.run_serve(str(corpus), once=args.once)


# ---------------------------------------------------------------- aicorpus（AI 对话语料）
def cmd_aicorpus(args, ds):
    """把本机各 AI 工具的对话记录接成语料。

    不需要微信数据（ds 可能为 None），这是它与其它命令的区别——
    语料来源是 `.workbuddy` / `.claude` 等目录，跟微信库无关。
    """
    from core import aicorpus

    srcs = aicorpus.discover()
    if not srcs:
        sys.exit("[x] 没找到任何 AI 对话记录目录\n"
                 "    这几个都不存在：~/.workbuddy/projects、~/.claude/projects、"
                 "~/.iflow/projects、~/.reasonix/sessions")
    if not getattr(args, "quiet", False):
        print(f"  [i] 发现 {len(srcs)} 个来源：", file=sys.stderr)
        for s in srcs:
            print(f"      {s.name:10s} {s.root}  （{s.note}）", file=sys.stderr)

    max_chars = getattr(args, "max_chars", None)
    turns, stats = aicorpus.collect(srcs, max_chars=max_chars)
    feat = aicorpus.style_features(turns)

    if args.format in ("json", "jsonl"):
        emit({"stats": stats, "features": feat}, args.format)
        return

    print(aicorpus.render_markdown(turns, stats, feat))

    if args.output:
        out = Path(args.output)
        r = aicorpus.write_corpus(turns, out)
        print(f"\n[✓] 语料已写出 → {r['jsonl']}")
        print(f"    共 {r['turns']:,} 条，按项目分 {r['projects']} 个文件（{out / 'by_project'}）")


# ---------------------------------------------------------------- persona（个人 bot 语料）
def cmd_persona(args, ds: Dataset):
    from core.persona import build_persona
    out = Path(args.output) if args.output else ROOT / "persona"
    print(f"  [i] 正在收集本人发言语料（全库扫描，约 1-2 分钟）…", file=sys.stderr)
    r = build_persona(ds, out)
    if args.format in ("json", "jsonl"):
        emit(r, args.format)
        return
    print(f"\n[\u2713] 个人语料包已生成 → {out}")
    print(f"    语料 {r['corpus']['corpus']:,} 条 / {r['corpus']['sessions']} 个会话")
    print(f"    平均长度 {r['profile']['avgLen']} 字")
    print(f"    风格画像: {r['styleProfile']}\n")


# ---------------------------------------------------------------- profile（画像蒸馏）
def cmd_profile(args, ds: Dataset):
    from core.profile import ProfileDistiller
    ai_mode = "off" if getattr(args, "no_ai", False) else "auto"
    pd = ProfileDistiller(ds, ai=ai_mode)
    frm = parse_time(getattr(args, "from"))
    to = parse_time(args.to)
    if ai_mode != "off" and not getattr(ds, "demo", False):
        # AI 分析要 30-60 秒，先打招呼，别让终端看着像卡死
        try:
            from core.aiprofile import AiProfileAnalyzer
            if AiProfileAnalyzer(ds=ds).available():
                print("  [i] 检测到大模型配置，正在生成 AI 人格分析"
                      "（约 30-60 秒，--no-ai 可跳过）…", file=sys.stderr)
        except (Exception, SystemExit):
            pass
    if args.session:
        d = pd.contact_profile(args.session, from_ts=frm, to_ts=to, top=args.top)
        title = d["session"]["displayName"]
    else:
        d = pd.self_profile(from_ts=frm, to_ts=to, max_msgs=args.max_msgs, top=args.top)
        title = ds.self_username() or "本人"
    if args.format in ("json", "jsonl"):
        emit(d, args.format)
        return
    if args.format in ("table", "csv"):
        print("  [!] 画像只支持 --format md|json，已按 markdown 输出", file=sys.stderr)
    md = pd.render_markdown(d)
    if args.output:
        out = Path(args.output)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(md, encoding="utf-8")
        print(f"[\u2713] 「{title}」画像已写入 {out}", file=sys.stderr)
    else:
        print(md)


# ---------------------------------------------------------------- export
def _collect_rows(ds: Dataset, sess: dict, from_ts=None, to_ts=None):
    """跨分片收集（薄封装，实现在 Dataset.collect_session_rows，GUI 导出共用）。"""
    return ds.collect_session_rows(sess, from_ts, to_ts)


def _export_textual(ds: Dataset, sess: dict, out_file: Path, fmt: str, args,
                    incremental: bool = False):
    """文本格式导出。incremental=True 时只处理新消息：
    txt/csv 追加到文件尾，json 读旧文件合并去重后重写。"""
    from core import export_state as es
    state = es.load_state(out_file.parent) if incremental else None
    frm = parse_time(getattr(args, "from", None))
    to = parse_time(getattr(args, "to", None))
    if incremental and state:
        since = (state.get("lastExportTime") or 0) + 1
        from_ts = since if frm is None else max(frm, since)   # 增量与显式范围取更严的
    else:
        from_ts = frm
    r = ds.messages(sess, limit=10 ** 9, order="asc", from_ts=from_ts, to_ts=to)
    msgs = r["messages"]
    if incremental and state and not msgs:
        return str(out_file), 0, 0          # 没有新消息，什么都不做

    out_file.parent.mkdir(parents=True, exist_ok=True)
    added = len(msgs)
    if fmt == "json":
        if incremental:
            out, added = es.merge_json_file(out_file, r)
            msgs = out["messages"]
        else:
            out_file.write_text(json.dumps(r, ensure_ascii=False, indent=2), encoding="utf-8")
    elif fmt == "csv":
        rows = [[fmt_time(m["createTime"]),
                 "out" if m["direction"] == "out" else "in",
                 m["senderName"] or "", m["kind"],
                 (m["content"] or "").replace("\n", " ")] for m in msgs]
        if incremental:
            added = es.append_csv(out_file, rows)
        else:
            import csv as _csv
            with open(out_file, "w", newline="", encoding="utf-8-sig") as f:
                w = _csv.writer(f)
                w.writerow(["时间", "方向", "发送者", "类型", "内容"])
                w.writerows(rows)
    else:  # txt
        lines = []
        for m in msgs:
            who = "我" if m["direction"] == "out" else (m["senderName"] or "对方")
            c = m["content"] or ""
            if m["kind"] == "image":
                c = "[图片]"
            elif m["kind"] == "voice":
                c = f"[语音 {m['voiceMs']}ms] {m['voiceText'] or ''}"
            elif m["kind"] == "video":
                c = "[视频]"
            elif m["kind"] == "file":
                c = f"[文件] {m['title'] or m['fileName'] or ''}"
            lines.append(f"[{fmt_time(m['createTime'])}] {who}: {c}")
        if incremental:
            added = es.append_text(out_file, lines)
        else:
            out_file.write_text("\n".join(lines) + "\n", encoding="utf-8")
    if not msgs and state:
        return str(out_file), 0, 0          # 没有新消息，什么都不做
    last = max((m["createTime"] for m in msgs), default=0) or (state or {}).get("lastExportTime", 0)
    prev = (state or {}).get("count", 0) if incremental else 0
    es.save_state(out_file.parent, sess["sessionId"], last, prev + added)
    return str(out_file), len(msgs), added


def _safe_dirname(s: str) -> str:
    bad = '<>:"/\\|?*'
    return "".join(c for c in s if c not in bad).strip() or "chat"


def cmd_export(args, ds: Dataset):
    from core.media import MediaStore
    from core.voice import VoiceStore
    from core.exporter import ChatExporter
    from core import export_state as es

    fmt = (args.export_format or "html").lower()
    inc = bool(getattr(args, "incremental", False))
    out_root = Path(args.output) if args.output else ROOT / "export"
    t_start = time.time()

    if args.all:
        targets = ds.sessions()
        if args.max_sessions:
            targets = targets[:args.max_sessions]
    else:
        s = ds.find_session(args.session or "")
        if not s:
            sys.exit(f"[x] 没找到会话「{args.session}」，先跑 mosu sessions")
        targets = [s]

    results = []
    media = None
    if fmt == "html":
        media = MediaStore(ds.user_dir, ROOT / ".cache").build()
        print(f"  [i] 媒体索引 {media.stats()}", file=sys.stderr)

    # 同名会话（不同 wxid）必须落不同目录，否则互相覆盖/屏蔽
    used_dirs: dict[str, str] = {}

    def _unique_dir(base: Path, sess: dict) -> Path:
        key = str(base)
        clash = key in used_dirs and used_dirs[key] != sess["sessionId"]
        if not clash and base.exists():
            st = es.load_state(base)
            clash = bool(st and st.get("sessionId") and st["sessionId"] != sess["sessionId"])
        if clash:
            base = base.parent / f"{base.name}_{sess['sessionId'][-6:]}"
        used_dirs[str(base)] = sess["sessionId"]
        return base

    for i, sess in enumerate(targets, 1):
        name = _safe_dirname(sess["displayName"])
        if fmt == "html":
            # 单会话：直接输出到 --output；--all：按会话名建子目录
            out_dir = out_root / name if (args.all or len(targets) > 1) else out_root
            out_dir = _unique_dir(out_dir, sess)
            out_dir.mkdir(parents=True, exist_ok=True)
            state = es.load_state(out_dir) if inc else None
            if state:
                # 增量：先看有没有新消息，没有就整个跳过（秒退）
                newest = ds.raw_messages(sess, limit=1, order="desc")
                last = newest[0][1]["create_time"] if newest else 0
                if last <= (state.get("lastExportTime") or 0):
                    print(f"  [{i}/{len(targets)}] {sess['displayName']} 无新消息，跳过"
                          f"（上次导出至 {fmt_time(state.get('lastExportTime'))}）", file=sys.stderr)
                    results.append({"path": str(out_dir / "index.html"), "count": 0,
                                    "added": 0, "session": sess["displayName"], "skipped": True})
                    continue
                print(f"  [i] 增量导出：上次至 {fmt_time(state.get('lastExportTime'))}，"
                      f"有新消息（最新 {fmt_time(last)}）", file=sys.stderr)
            # HTML 是整体文件：有新消息就全量重渲染（媒体命中磁盘缓存，很快）；
            # state 只用于上面"有无新消息"的判断，不当数据过滤器
            h_frm = parse_time(getattr(args, "from", None))
            h_to = parse_time(getattr(args, "to", None))
            rows, names, self_id = _collect_rows(ds, sess, h_frm, h_to)
            voice_map = {}
            if args.with_media:
                try:
                    m0 = ds.plain("message/media_0.db")
                    voice_map = VoiceStore(m0).prepare(rows, out_dir, ROOT / "scripts" / "silk_batch.cjs")
                except Exception as e:
                    print(f"  [!] 语音跳过: {str(e)[:60]}", file=sys.stderr)
            from core.media import build_emoticon_getter
            exp = ChatExporter(media, out_dir, voice_map=voice_map,
                               emoticon_getter=build_emoticon_getter(ds.user_dir, ROOT / ".cache"))
            path = exp.export(rows, sender_names=names, self_id=self_id, title=sess["displayName"],
                              subtitle=f"{sess['sessionId']} · 共 {len(rows)} 条 · {ds.user_dir.name}")
            added = len(rows) - (state.get("count") or 0) if state else len(rows)
            last = max((r.get("create_time") or 0) for r in rows) if rows else 0
            es.save_state(out_dir, sess["sessionId"], last, len(rows))
            results.append({"path": path, "count": len(rows), "added": max(0, added),
                            "session": sess["displayName"], "media": dict(exp.stats)})
            if not args.quiet:
                print(f"  [{i}/{len(targets)}] {sess['displayName']} → {path}"
                          f"（{len(rows)} 条{'，新增 ' + str(max(0, added)) if inc else ''}）",
                      file=sys.stderr)
        else:
            # --output 以目标后缀结尾就当文件用，否则当目录
            if args.output and args.output.lower().endswith(f".{fmt}"):
                out_file = Path(args.output)
                state_dir = out_file.parent
            else:
                out_file = out_root / f"{name}.{fmt}"
                state_dir = out_root
            path, n, added = _export_textual(ds, sess, out_file, fmt, args, incremental=inc)
            skipped = bool(inc and n == 0)
            results.append({"path": path, "count": n, "added": added,
                            "session": sess["displayName"], "skipped": skipped})
            if not args.quiet:
                if skipped:
                    print(f"  [{i}/{len(targets)}] {sess['displayName']} 无新消息，跳过",
                          file=sys.stderr)
                else:
                    tail = f"，新增 {added}" if inc else ""
                    print(f"  [{i}/{len(targets)}] {sess['displayName']} → {path}"
                          f"（{n} 条{tail}）", file=sys.stderr)

    if args.format in ("json", "jsonl"):
        emit({"exported": results, "count": len(results),
              "cost": round(time.time() - t_start, 1)}, args.format)
    else:
        total = sum(r["count"] for r in results)
        added_total = sum(r.get("added", 0) for r in results)
        skipped = sum(1 for r in results if r.get("skipped"))
        note = f"（新增 {added_total} 条，跳过 {skipped} 个无新消息会话）" if inc else ""
        print(f"\n[✓] 导出完成 {len(results)} 个会话 / {total} 条消息{note}"
              f"（{time.time()-t_start:.1f}s）")
        print(f"    目录: {out_root}\n")


# ---------------------------------------------------------------- mcp
def cmd_mcp(args, ds: Dataset):
    from core.mcp_server import run_stdio, self_test
    cmd = args.mcp_cmd or "serve"
    if cmd == "serve":
        print("  [i] MCP server（stdio）启动，日志走 stderr", file=sys.stderr)
        return run_stdio(args.db_path, key_hex=args.key)
    if cmd == "selftest":
        return self_test()
    if cmd == "config":
        import json as _j
        entry = {
            "mosu": {
                "command": sys.executable or "python",
                "args": [str(ROOT / "core" / "mcp_server.py")],
                "env": {"PYTHONIOENCODING": "utf-8"},
            }
        }
        print(_j.dumps(entry, ensure_ascii=False, indent=2))
        print(f"\n  把上面这段加进 ~/.workbuddy/mcp.json 的 mcpServers 里，"
              f"然后在连接器管理页点「信任」。", file=sys.stderr)
        return 0
    not_implemented("mcp", "可用: serve | selftest | config")


def cmd_dispatch(args, ds: Dataset):
    """派活通道 CLI。

    把活派给**跑着的**墨溯 GUI（派活服务端在 GUI 进程里，端口 8790）。
    这个命令自己不碰数据——它只是个客户端，所以不需要 db-path / key。

    用法：
      mosu dispatch send --question "我上个月跟谁聊得最多？"
      mosu dispatch send --question "..." --wait        # 等结果
      mosu dispatch queue --question "..."             # 排队
      mosu dispatch steer --message "重点看工作相关的"  # 引导当前这轮
      mosu dispatch status                             # 看现在在跑什么
      mosu dispatch runs --limit 10                    # 列历史
      mosu dispatch wait --run-id <id> --timeout 120   # 等某轮
    """
    from core import dispatch as dp

    cmd = args.dispatch_cmd or "status"

    if cmd == "endpoint":
        ep = dp.read_endpoint()
        tok = dp.read_token()
        if not ep:
            print("[x] 没找到派活端点——墨溯 GUI 没在跑？先 `mosu gui`")
            return 1
        if args.json:
            print(json.dumps({"endpoint": ep, "token": tok}, ensure_ascii=False,
                             indent=2))
        else:
            print(f"端点：{ep.get('host')}:{ep.get('port')}")
            print(f"协议版本：{ep.get('protocol')}")
            print(f"服务 PID：{ep.get('pid')}")
            print(f"token：{(tok[:8] + '…') if tok else '（无）'}")
            print(f"token 文件：{dp.token_path()}")
        return 0

    if cmd == "send" or cmd == "queue":
        q = (args.question or "").strip()
        if not q:
            print("[x] 缺少 --question")
            return 1
        req = dp.make_request(cmd, question=q)
    elif cmd == "steer":
        msg = (args.message or "").strip()
        if not msg:
            print("[x] 缺少 --message")
            return 1
        req = dp.make_request("steer", message=msg,
                              question=(args.question or "").strip() or None)
    elif cmd == "wait":
        req = dp.make_request("wait", run_id=args.run_id,
                              timeout=args.timeout)
    elif cmd == "runs":
        # --limit 来自 common 父解析器（SUPPRESS 默认，没给就不存在）
        req = dp.make_request("runs",
                              limit=getattr(args, "limit", None) or 30)
    elif cmd == "tail":
        req = dp.make_request("tail", run_id=args.run_id,
                              n=getattr(args, "n", None) or 20)
    elif cmd == "stop":
        req = dp.make_request("stop", run_id=args.run_id,
                              reason=getattr(args, "reason", "") or None)
    elif cmd == "stream":
        # stream 走**独立的流式通道**，不走下面的 call()
        return _dispatch_stream(args)
    else:
        req = dp.make_request("status")

    resp = dp.call(req, timeout=max(10.0, float(args.timeout or 30) + 30))

    if not resp.get("ok"):
        err = resp.get("error") or {}
        code = err.get("code") or "UNKNOWN"
        msg = err.get("message") or "未知错误"
        if args.json:
            print(json.dumps(resp, ensure_ascii=False, indent=2))
        else:
            print(f"[x] {code}：{msg}")
            if code == dp.ERR_UNAUTHORIZED:
                print("    token 不对——是不是墨溯重启过？重新看 `mosu dispatch endpoint`")
            elif code == dp.ERR_BUSY:
                print("    墨溯正忙：改用 queue 排队，或 steer 引导当前这轮")
        return 1

    result = resp.get("result") or {}

    if args.json:
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0

    # ---- 人类可读输出
    if cmd in ("send", "queue"):
        if result.get("queued"):
            print(f"[排队] 位置 {result.get('position')}，"
                  f"runId={result.get('runId')}")
            print("（当前那轮跑完就自动开始）")
        else:
            print(f"[已受理] runId={result.get('runId')}")
        if getattr(args, "wait", False):
            return _dispatch_wait(result.get("runId"), args)
        return 0

    if cmd == "steer":
        if result.get("delivered"):
            print(f"[已引导] 消息已递进当前这轮（runId={result.get('runId')}）")
        else:
            print(f"[提示] {result.get('note')}（runId={result.get('runId')}）")
        return 0

    if cmd == "status":
        cur = result.get("current")
        if cur:
            print(f"[在跑] {cur.get('question')}")
            print(f"       runId={cur.get('runId')}，"
                  f"已跑 {round(__import__('time').time() - (cur.get('since') or 0), 1)} 秒")
        else:
            print("[空闲] 当前没有在跑的任务")
        if result.get("queued"):
            print(f"[排队] {result.get('queued')} 个")
            for q in result.get("queue") or []:
                print(f"       - {q.get('question')}")
        print(f"[已完成] {result.get('finished')} 轮")
        return 0

    if cmd == "runs":
        runs = result.get("runs") or []
        if not runs:
            print("（还没有历史记录）")
            return 0
        for r in runs:
            print(f"{r.get('createdAt') and _fmt_ts(r.get('createdAt'))}  "
                  f"{r.get('stepsCount')}步 {r.get('evidenceCount')}证据  "
                  f"{r.get('question')}")
        return 0

    if cmd == "wait":
        st = result.get("status")
        if st == "done":
            res = result.get("result") or {}
            print(res.get("answer") or "（没有答案）")
            ev = res.get("evidence") or []
            if ev:
                print(f"\n（{len(ev)} 条证据，{len(res.get('steps') or [])} 步查询，"
                      f"{result.get('cost')} 秒）")
            return 0
        if st == "error":
            print(f"[x] 任务失败：{result.get('error')}")
            return 1
        if st == "cancelled":
            res = result.get("result") or {}
            print(f"[已取消] {res.get('cancelReason') or '外部取消'}")
            if res.get("answer"):
                print(f"（取消前已查到的内容：{res['answer'][:200]}）")
            return 0
        print(f"[{st}] {result.get('note') or ''}")
        return 0

    if cmd == "tail":
        if args.json:
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return 0
        msgs = result.get("messages") or []
        if not msgs:
            print("（还没有消息）")
        for m in msgs:
            kind = m.get("kind")
            if kind == "message":
                print(f"[{m.get('role')}] {m.get('text')}")
            else:
                print(f"[工具] {m.get('tool')}：{m.get('text')}")
        la = result.get("lastAssistant")
        if la:
            print("\n—— 最后一条助手回复 ——")
            print(la)
        return 0

    if cmd == "stop":
        if result.get("stopped"):
            print(f"[已停止] runId={result.get('runId')}")
        else:
            print(f"[已请求取消] {result.get('note')} "
                  f"（runId={result.get('runId')}）")
        return 0

    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0


def _dispatch_stream(args) -> int:
    """流式看运行时事件（迭代 9）。

    走 NDJSON 通道：服务端边跑边推，这里逐行读并打印。

    `--since` 是游标：断线重连时带上上次收到的 seq，
    服务端会先补齐 seq > since 的历史，再接实时。
    """
    from core import dispatch as dp
    req = dp.make_request("stream",
                          run_id=getattr(args, "run_id", None),
                          since=int(getattr(args, "since", 0) or 0),
                          timeout=float(getattr(args, "timeout", 300) or 300))
    idle_to = float(getattr(args, "idle_timeout", 0) or 0)
    if idle_to > 0:
        req["idleTimeout"] = idle_to
    as_json = bool(getattr(args, "json", False))

    def _on_event(ev: dict) -> None:
        if as_json:
            print(json.dumps(ev, ensure_ascii=False))
        else:
            kind = ev.get("kind") or ""
            text = (ev.get("text") or "").replace("\n", " ")
            label = ev.get("label") or ev.get("tool") or ""
            prefix = {
                "runStarted": "▶",
                "toolFinished": "·",
                "toolStarted": "·",
                "steer": "↪",
                "status": "◆",
                "runCompleted": "✔",
                "runFailed": "✘",
                "runCancelled": "⊘",
            }.get(kind, "·")
            tail = f" {text[:160]}" if text else ""
            print(f"{prefix} [{kind}] {label}{tail}", flush=True)

    res = dp.stream(req, on_event=_on_event,
                    timeout=float(getattr(args, "timeout", 300) or 300) + 30)
    if not res.get("ok"):
        err = res.get("error") or {}
        print(f"[x] {err.get('code')}：{err.get('message')}")
        return 1
    print(f"\n（收到 {res.get('count')} 条事件，末序号 {res.get('lastSeq')}）")
    return 0


def _dispatch_wait(run_id: str | None, args) -> int:
    """等某轮跑完并打印结果。

    单独抽出来是因为 send --wait 与 wait 子命令共用同一段逻辑。
    """
    from core import dispatch as dp
    req = dp.make_request("wait", run_id=run_id,
                          timeout=getattr(args, "timeout", 300))
    resp = dp.call(req, timeout=max(10.0, float(getattr(args, "timeout", 300) or 30) + 30))
    if not resp.get("ok"):
        err = resp.get("error") or {}
        print(f"[x] {err.get('code')}：{err.get('message')}")
        return 1
    result = resp.get("result") or {}
    st = result.get("status")
    if st == "done":
        res = result.get("result") or {}
        if getattr(args, "json", False):
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return 0
        print(res.get("answer") or "（没有答案）")
        ev = res.get("evidence") or []
        if ev:
            print(f"\n（{len(ev)} 条证据，{len(res.get('steps') or [])} 步查询，"
                  f"{result.get('cost')} 秒）")
        return 0
    if st == "error":
        print(f"[x] 任务失败：{result.get('error')}")
        return 1
    if st == "cancelled":
        res = result.get("result") or {}
        print(f"[已取消] {res.get('cancelReason') or '外部取消'}")
        if res.get("answer"):
            print(f"（取消前已查到的内容：{res['answer'][:200]}）")
        return 0
    print(f"[{st}] {result.get('note') or ''}")
    return 0


def _fmt_ts(ts) -> str:
    """时间戳 → "11-02 02:05"。"""
    try:
        import datetime as _dt
        return _dt.datetime.fromtimestamp(float(ts)).strftime("%m-%d %H:%M")
    except Exception:
        return ""


# ---------------------------------------------------------------- 入口
def cmd_qq(args, ds=None):
    """QQ NT 数据库：识别 / 验 key / 解密。

    与微信命令组互不干扰：这里用的是独立的位置参数 db，不读 --db-path，
    Dataset 也不参与（main 里对 qq 做了短路）。
    """
    from core import qqnt
    from core.qqnt_wrapper import NotQQNTError

    sub = getattr(args, "qq_cmd", "info")

    if sub == "locate":
        hits = qqnt.locate(args.root)
        if not hits:
            print("没有找到 nt_msg.db。请用 --root 指定 QQ 数据目录，或直接给 db 路径。")
            return 1
        for h in hits:
            print(f"{h.stat().st_size:>14,}  {h}")
        return 0

    db = args.db
    if not db:
        hits = qqnt.locate(args.root)
        if not hits:
            print("请给 nt_msg.db 路径（或先跑 mosu qq locate）")
            return 2
        db = str(hits[0])
        print(f"· 自动选中：{db}")

    try:
        meta = qqnt.info(db)
    except NotQQNTError as e:
        print(f"❌ {e}")
        return 2

    if sub == "info":
        spec = meta["spec"]
        print(f"路径    {meta['path']}")
        print(f"体积    {meta['bytes']:,} 字节")
        print(f"外壳头  {meta['header_len']} 字节，salt {meta['salt']}")
        print(f"标记    {meta['marker'] or '-'}   rand {meta['rand'] or '-'}")
        print(f"参数    page={spec['page_size']} reserve={spec['reserve']} "
              f"kdf={spec['kdf_hash']}×{spec['kdf_iter']} mac={spec['mac_hash']}")
        return 0

    if not args.key:
        print("需要 --key（16 字符口令，或 x'<64hex><32hex>'）")
        return 2

    if sub == "verify":
        ok, detail = qqnt.verify(db, args.key)
        print("✅ key 通过" if ok else "❌ key 不对")
        if not ok:
            print(f"  mac_ok={detail.get('mac_ok')} header_ok={detail.get('header_ok')}")
        return 0 if ok else 1

    # unlock
    out = args.out
    if not out:
        from pathlib import Path
        out = str(Path(db).with_name(Path(db).stem + "_plain.db"))
    stats = qqnt.unlock(db, args.key, out, allow_mismatch=args.allow_mismatch)
    print(f"✅ 已写出 {stats['out']}")
    print(f"   {stats['pages']} 页，{stats['bytes']:,} 字节，"
          f"HMAC 失配 {stats['mismatched']} 页")
    print("   验证：python3 -c \"import sqlite3;"
          f"print(sqlite3.connect(r'{stats['out']}').execute("
          "'select count(*) from sqlite_master').fetchall())\"")
    return 0


def build_parser():
    # 子命令也能接收的全局项（default=SUPPRESS，避免覆盖主 parser 已解析的值）
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--limit", type=int, default=argparse.SUPPRESS, help="条数限制")
    common.add_argument("--format", default=argparse.SUPPRESS,
                        choices=["json", "jsonl", "table", "csv", "markdown"], help="输出格式")
    common.add_argument("--db-path", dest="db_path", default=argparse.SUPPRESS, help="微信账号目录")
    common.add_argument("--key", default=argparse.SUPPRESS, help="64 位 hex 数据库密钥")
    common.add_argument("--quiet", action="store_true", default=argparse.SUPPRESS, help="不打印过程日志")
    common.add_argument("--wxid", default=argparse.SUPPRESS,
                        help="临时指定账号（不改默认），见 mosu account")
    common.add_argument("--refresh", action="store_true", default=argparse.SUPPRESS, help="忽略缓存重新解密")
    common.add_argument("--with-wal", action="store_true", default=argparse.SUPPRESS, help="尝试合并 WAL 帧")

    common2 = argparse.ArgumentParser(add_help=False)
    common2.add_argument("--limit", type=int, default=argparse.SUPPRESS, help="条数限制")
    common2.add_argument("--format", default=argparse.SUPPRESS,
                         choices=["json", "jsonl", "table", "csv", "markdown"], help="输出格式")
    common2.add_argument("--quiet", action="store_true", default=argparse.SUPPRESS)

    ap = argparse.ArgumentParser(prog="mosu", description="墨溯 · 微信本地数据 CLI")
    ap.add_argument("--db-path", dest="db_path", help="微信账号目录（含 db_storage）")
    ap.add_argument("--key", help="手动指定 64 位 hex 数据库密钥")
    ap.add_argument("--wxid", help="指定微信账户 wxid（可选）")
    ap.add_argument("--format", default="table",
                    choices=["json", "jsonl", "table", "csv", "markdown"], help="输出格式")
    ap.add_argument("--limit", type=int, default=20, help="条数限制")
    ap.add_argument("--quiet", action="store_true", help="不打印过程日志")
    ap.add_argument("--refresh", action="store_true", help="忽略缓存重新解密")
    ap.add_argument("--with-wal", action="store_true", help="尝试合并 WAL 帧（实验性）")
    sub = ap.add_subparsers(dest="cmd")

    p = sub.add_parser("status", help="检查配置与数据库连接", parents=[common])
    p.set_defaults(func=cmd_status)

    p = sub.add_parser("init", help="初始化配置", parents=[common2])
    p.add_argument("--db-path", dest="db_path")
    p.add_argument("--key")
    p.add_argument("--wxid")
    p.set_defaults(func=cmd_init)

    p = sub.add_parser("config", help="配置管理", parents=[common2])
    p.add_argument("config_cmd", choices=["show", "set"])
    p.add_argument("--db-path", dest="db_path")
    p.add_argument("--key")
    p.add_argument("--wxid")
    p.add_argument("--default-limit", dest="default_limit", type=int)
    p.set_defaults(func=cmd_config)

    # 模型目录（迭代 13 补：迭代 6 只做了 GUI 入口，CLI 侧零命令）
    #
    # 为什么用 parents=[common2] 而不是 common：模型目录跟微信数据无关，
    # 不该要 --db-path / --key。common2 只有 --limit/--format/--quiet。
    #
    # 位置参数的设计（arg1 / arg2 两个槽位在不同子命令下含义不同）：
    # argparse 的位置参数是**按顺序**分配的，nargs="*" 又只能放最后，
    # 所以「use 要两个位置参数、enabled 要 N 个规则、endpoint 要动作+ID」
    # 三种形状没法用同一套位置参数表达。
    # 与其塞 5 个语义重叠的可选位置参数（argparse 自己都说不清），
    # 不如固定两个槽位、由子命令自己解释——argparse 只负责把字符串收进来，
    # 语义解释权交给命令函数（这是 CLI 该有的分工）。
    p = sub.add_parser("models", help="模型目录：端点、家族分组、三态、启用名单",
                       parents=[common2])
    p.add_argument("models_cmd", nargs="?", default="list",
                   choices=["list", "endpoints", "use", "enabled", "probe",
                            "endpoint"],
                   help="list=目录总览 endpoints=端点列表 "
                        "use=切换活跃模型 enabled=设启用名单 probe=探测端点模型 "
                        "endpoint=端点增删")
    p.add_argument("arg1", nargs="?", default="",
                   help="use:端点ID / endpoint:动作(add|rm)")
    p.add_argument("arg2", nargs="?", default="",
                   help="use:模型ID / endpoint:端点ID")
    p.add_argument("--pattern", dest="patterns", action="append", default=[],
                   help="enabled 用：启用规则，可重复（如 --pattern 'deepseek-*'）")
    p.add_argument("--show", action="store_true",
                   help="enabled --show：只看当前名单，不改（默认行为也是只读）")
    p.add_argument("--all", dest="enable_all", action="store_true",
                   help="enabled --all：清空名单 = 全部启用")
    p.add_argument("--base-url", dest="base_url", default="",
                   help="probe / endpoint add 用：接口地址")
    p.add_argument("--api-key", dest="api_key", default="",
                   help="probe / endpoint add 用：API Key（明文，慎用）")
    p.add_argument("--label", default="", help="endpoint add 用：端点显示名")
    p.add_argument("--provider", default="", help="endpoint add 用：provider 名")
    p.add_argument("--model", dest="models", action="append", default=[],
                   help="endpoint add 用：模型 id，可重复")
    p.set_defaults(func=cmd_models)

    # 注意：--db-path/--key 已由 common 提供，这里不重复定义（同 option string 会冲突）
    p = sub.add_parser("account", help="多账号管理", parents=[common])
    p.add_argument("account_cmd", nargs="?",
                   choices=["list", "current", "add", "use", "remove"], default="list")
    p.add_argument("name", nargs="?")
    p.add_argument("--img-key", dest="img_key", default=argparse.SUPPRESS)
    p.add_argument("--use", action="store_true", default=argparse.SUPPRESS,
                   help="add 后直接设为当前账号")
    p.set_defaults(func=cmd_account)

    p = sub.add_parser("key", help="密钥管理", parents=[common])
    p.add_argument("key_cmd", choices=["get", "test", "set", "find", "import-passphrase", "migrate"])
    p.add_argument("hex", nargs="?", help="set/import-passphrase 用的 64 位 hex")
    p.add_argument("--full", action="store_true")
    p.add_argument("--no-save", action="store_true", help="find 时只显示不写入密钥库")
    p.set_defaults(func=cmd_key)

    p = sub.add_parser("sessions", help="列出会话", parents=[common])
    p.add_argument("--type", choices=["private", "group", "mp"])
    p.add_argument("--offset", type=int, default=0)
    p.set_defaults(func=cmd_sessions)

    p = sub.add_parser("messages", help="查询会话消息", parents=[common])
    p.add_argument("session")
    p.add_argument("--from", dest="from")
    p.add_argument("--to", dest="to")
    p.add_argument("--type", choices=["text", "image", "voice", "video", "file", "emoji", "system"])
    p.add_argument("--direction", choices=["in", "out"])
    p.add_argument("--cursor")
    p.add_argument("--offset", type=int, default=0)
    p.add_argument("--order", choices=["asc", "desc"], default="desc")
    p.set_defaults(func=cmd_messages)

    p = sub.add_parser("contacts", help="联系人", parents=[common])
    p.add_argument("contact_cmd", nargs="?", choices=["info"])
    p.add_argument("contact", nargs="?")
    p.add_argument("--type", choices=["friend", "group", "mp", "former_friend"])
    p.add_argument("--all", dest="all_contacts", action="store_true", help="含无昵称/群聊的全部条目")
    p.add_argument("--sort", choices=["messages", "name"], default="messages")
    p.add_argument("--offset", type=int, default=0)
    p.set_defaults(func=cmd_contacts)

    p = sub.add_parser("search", help="全文搜索", parents=[common])
    p.add_argument("keyword")
    p.add_argument("--session")
    p.add_argument("--from", dest="from")
    p.add_argument("--to", dest="to")
    p.set_defaults(func=cmd_search)

    p = sub.add_parser("stats", help="统计分析", parents=[common])
    p.add_argument("stats_cmd", choices=["global", "contacts", "time", "session", "keywords", "group"])
    p.add_argument("session", nargs="?")
    p.add_argument("group", nargs="?")
    p.add_argument("--top", type=int, default=20)
    p.add_argument("--by", choices=["hour", "weekday", "month", "date"], default="month")
    p.add_argument("--from", dest="from")
    p.add_argument("--to", dest="to")
    p.set_defaults(func=cmd_stats)

    p = sub.add_parser("moments", help="朋友圈", parents=[common])
    p.add_argument("--user")
    p.add_argument("--from", dest="from")
    p.add_argument("--to", dest="to")
    p.set_defaults(func=cmd_moments)

    p = sub.add_parser("bot", help="数字分身：云端 LLM + RAG 风格锚点 + 规则硬校验",
                       parents=[common])
    p.add_argument("bot_cmd", nargs="?", choices=["serve", "test"], default="serve")
    p.add_argument("query", nargs="*", help="test 模式的问题")
    p.add_argument("--corpus", help="语料 jsonl 路径，默认 persona/corpus.jsonl")
    p.add_argument("--port", type=int, default=int(os.environ.get("MOSU_BOT_PORT", "8787")))
    p.add_argument("--dry", action="store_true", help="只看 prompt 组装，不调 LLM")
    p.set_defaults(func=cmd_bot)

    p = sub.add_parser("gui", help="本地 Web 控制台：对话调试 + 通道状态 + 消息流水 + 数据浏览",
                       parents=[common])
    p.add_argument("gui_cmd", nargs="?",
                   choices=["install", "uninstall", "task",
                            "shortcut", "unshortcut"], default=None,
                   help="install=常驻+桌面快捷方式 shortcut/unshortcut=桌面入口 "
                        "uninstall/task=管理")
    p.add_argument("--corpus", help="语料 jsonl 路径，默认 persona/corpus.jsonl")
    p.add_argument("--port", type=int, default=int(os.environ.get("MOSU_GUI_PORT", "8788")))
    p.add_argument("--no-browser", action="store_true", help="只起服务，不自动开浏览器")
    p.set_defaults(func=cmd_gui)

    p = sub.add_parser("wechat", help="微信通道（ClawBot/iLink，自研不依赖 OpenClaw）",
                       parents=[common])
    p.add_argument("wechat_cmd", nargs="?",
                   choices=["login", "serve", "status", "logout",
                            "install", "uninstall", "task"], default="status")
    p.add_argument("--corpus", help="语料 jsonl 路径，默认 persona/corpus.jsonl")
    p.add_argument("--once", action="store_true", help="只轮询一轮就退出（调试用）")
    p.set_defaults(func=cmd_wechat)

    p = sub.add_parser("persona", help="个人 bot 素材：本人发言语料 + 风格画像",
                       parents=[common])
    p.add_argument("--output", help="输出目录，默认 <项目>/persona")
    p.set_defaults(func=cmd_persona)

    p = sub.add_parser("aicorpus",
                       help="AI 对话语料：把 .workbuddy/.claude 等目录的对话记录接进语料库",
                       parents=[common])
    p.add_argument("--output", help="输出目录（给出才会写盘，否则只打印报告）")
    p.add_argument("--max-chars", dest="max_chars", type=int, default=None,
                   help="只取最近 N 个字符（画像用，避免全量太重）")
    p.set_defaults(func=cmd_aicorpus)

    p = sub.add_parser("profile", help="画像蒸馏（不给会话名=全库个人画像）",
                       parents=[common])
    p.add_argument("session", nargs="?", help="联系人/群名；不给则蒸馏全库个人画像")
    p.add_argument("--from", dest="from", help="起始时间")
    p.add_argument("--to", dest="to", help="结束时间")
    p.add_argument("--top", type=int, default=15, help="榜单条数")
    p.add_argument("--max-msgs", type=int, default=30000,
                   help="全库画像扫描的消息上限（按最近活跃排序）")
    p.add_argument("--no-ai", action="store_true",
                   help="不生成 AI 人格分析章节（只输出纯本地统计画像）")
    p.add_argument("--output", help="写入文件（默认打印到终端）")
    p.set_defaults(func=cmd_profile, format="markdown")

    p = sub.add_parser("report", help="年度报告", parents=[common])
    p.add_argument("--year", type=int)
    p.add_argument("--all-time", action="store_true")
    p.add_argument("--session")
    p.add_argument("--top-contacts", type=int, default=10)
    p.add_argument("--top-keywords", type=int, default=20)
    p.set_defaults(func=cmd_report)

    p = sub.add_parser("export", help="导出聊天数据", parents=[common])
    p.add_argument("session", nargs="?")
    p.add_argument("--all", action="store_true")
    p.add_argument("--output")
    p.add_argument("--from", dest="from")
    p.add_argument("--to", dest="to")
    p.add_argument("--with-media", action="store_true", help="含语音转码（较慢）")
    p.add_argument("--export-format", dest="export_format",
                   choices=["html", "json", "csv", "txt"], default="html")
    p.add_argument("--max-sessions", type=int, help="--all 时最多导出多少个会话")
    p.add_argument("--incremental", action="store_true",
                   help="增量导出：只处理上次导出之后的新消息（txt/csv 追加、"
                        "json 合并、HTML 媒体走磁盘缓存）")
    p.set_defaults(func=cmd_export)

    p = sub.add_parser("mcp", help="MCP Server（stdio）", parents=[common])
    p.add_argument("mcp_cmd", nargs="?", choices=["serve", "selftest", "config"],
                   default="serve", help="serve=起服务 selftest=自测 config=打印接入配置")
    p.set_defaults(func=cmd_mcp)

    p = sub.add_parser("dispatch", help="派活通道：把活派给跑着的墨溯",
                       parents=[common])
    p.add_argument("dispatch_cmd", nargs="?", default="status",
                   choices=["send", "queue", "steer", "status", "runs", "wait",
                            "endpoint", "stream", "tail", "stop"],
                   help="send=立刻开跑 queue=排队 steer=引导当前这轮 "
                        "status=看状态 runs=列历史 wait=等结果 "
                        "endpoint=打印接入信息 "
                        "stream=流式看运行时事件 tail=取末几条回复 "
                        "stop=取消正在跑的那轮")
    p.add_argument("--question", help="要问的问题（send/queue 用）")
    p.add_argument("--message", help="引导内容（steer 用）")
    p.add_argument("--run-id", help="等哪一轮（wait/tail/stop/stream 用）")
    p.add_argument("--timeout", type=float, default=300,
                   help="wait/stream 最多等多少秒（默认 300）")
    p.add_argument("--since", type=int, default=0,
                   help="stream 的游标：只要 seq 大于它的（断线重连用）")
    p.add_argument("--idle-timeout", type=float, default=0,
                   help="stream 空闲多少秒后收尾（默认 30；指定轮次时不过期）")
    p.add_argument("--n", type=int, default=20,
                   help="tail 取末几条（默认 20）")
    p.add_argument("--reason", default="", help="stop 的取消原因")
    # --limit 已在 common 父解析器里（argparse.SUPPRESS 默认），
    # 这里不能重复定义，否则 argparse 直接报 conflict。
    p.add_argument("--wait", action="store_true",
                   help="send/queue 之后等它跑完并打印答案")
    p.add_argument("--json", action="store_true", help="输出原始 JSON")
    p.set_defaults(func=cmd_dispatch)

    p = sub.add_parser("qq", help="QQ NT 数据库：识别 / 验 key / 解密")
    p.add_argument("qq_cmd", choices=["info", "verify", "unlock", "locate"])
    p.add_argument("db", nargs="?", help="nt_msg.db 路径（省略则自动搜索）")
    p.add_argument("--key", help="16 字符口令，或 x'<64hex><32hex>'")
    p.add_argument("--out", help="unlock 输出 sqlite 路径")
    p.add_argument("--root", help="locate 的搜索根目录")
    p.add_argument("--allow-mismatch", dest="allow_mismatch", type=int, default=2,
                   help="unlock 容忍的 HMAC 失配页数（默认 2，空闲页可能陈旧）")
    p.set_defaults(func=cmd_qq)

    return ap


def _precheck_time_args(args):
    """在**加载数据之前**校验时间参数。

    为什么必须提前：Dataset 构造会去定位微信数据目录，找不到就 SystemExit。
    早先的顺序是「先建 Dataset → 再解析时间」，于是用户写错 `--from` 时
    看到的第一句是「没找到微信数据目录，请用 --db-path 指定」——
    明明是自己的时间写错了，却被引导去查数据路径，完全指错方向。

    参数校验早于资源加载，是 CLI 该有的次序：先告诉用户「你写错了什么」，
    再告诉他「环境缺什么」。两件事同时存在时，参数错优先。
    """
    for attr, is_end in (("from", False), ("to", True)):
        v = getattr(args, attr, None)
        if v in (None, ""):
            continue
        parse_time(v, end=is_end)


def main():
    ap = build_parser()
    args = ap.parse_args()
    if not getattr(args, "func", None):
        ap.print_help()
        return
    if args.cmd in ("init", "config") and getattr(args, "config_cmd", "show") == "show" and args.cmd == "config":
        pass
    wxid = getattr(args, "wxid", None)
    try:
        # 先校验参数，再加载数据——顺序反了会把用户引向错误方向
        _precheck_time_args(args)
    except ValueError as e:
        sys.exit(str(e))
    # dispatch 是**纯客户端**命令：它只跟派活服务端说话，不碰本地数据。
    # 所以不该要求 db-path / key，也不该因为找不到数据目录就报错退出。
    #
    # models 同理：它只读写 ~/.mosu/config.json 里的 LLM 配置，
    # 跟微信数据库毫无关系。所以放在同一处短路——
    # 否则用户「只是想看看现在用的哪个模型」，却先被要求配好微信数据库密钥，
    # 完全是两件事。
    if args.cmd in ("dispatch", "models", "qq"):
        try:
            _rc = args.func(args, None)
        except ValueError as e:
            sys.exit(str(e))
        # 命令用「返回非 0」表达失败时，必须转成进程退出码。
        # 否则脚本/CI 看到的是 exit 0 + 满屏错误信息，判断不了成败。
        if isinstance(_rc, int) and _rc != 0:
            sys.exit(_rc)
        return
    try:
        ds = Dataset(data_dir=args.db_path, key_hex=args.key, refresh=args.refresh,
                     quiet=args.quiet, with_wal=args.with_wal, account=wxid)
    except SystemExit:
        # account/config 是配置管理命令，本身不碰数据，没配好也要能跑
        if args.cmd in ("account", "config", "aicorpus"):
            ds = None
        else:
            raise
    try:
        _rc = args.func(args, ds)
    except ValueError as e:
        # 参数非法（如 --from 写错）。以前 core 层用 SystemExit 报这类错，
        # Python 会打印消息并以 1 退出；改抛 ValueError 后若不在这里接住，
        # 用户看到的就是一整段 traceback。sys.exit(str) 保持原有输出完全一致。
        sys.exit(str(e))
    # 命令用「返回非 0」表达失败时，必须转成进程退出码。
    # 否则脚本/CI 看到的是 exit 0 + 满屏错误信息，判断不了成败。
    # bool 是 int 的子类，排除掉（True 会被误当成失败）。
    if isinstance(_rc, int) and not isinstance(_rc, bool) and _rc != 0:
        sys.exit(_rc)


if __name__ == "__main__":
    main()
