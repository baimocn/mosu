"""Exercise the compiled CLI against loopback fixtures only, never a real account."""
import datetime as dt
import json
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from urllib.parse import parse_qs, unquote, urlsplit

BIN = Path(sys.argv.pop(1)).resolve()
BASE = "/v1/accounts/acct"
DM = "friend"
GROUP = "room@chatroom"
BODY = "测试消息-隐私标记"
ANSWER = "行，晚点聊"


def stamp():
    return dt.datetime.now(dt.timezone.utc).isoformat()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def respond(self, data, code=200):
        buf = json.dumps(data).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(buf)))
        self.end_headers()
        self.wfile.write(buf)

    def do_GET(self):
        s = self.server
        url = urlsplit(self.path)
        query = parse_qs(url.query)
        path = unquote(url.path)
        s.reads.append(path)
        if self.headers.get("Authorization") != "Bearer synthetic-token":
            return self.respond({}, 401)
        if path == BASE:
            return self.respond(s.account.copy())
        if path == BASE + "/events":
            if query.get("newest") == ["true"]:
                items = s.events[-1:]
            elif s.expired:
                s.expired = False
                return self.respond({"code": "event_cursor_expired"}, 410)
            else:
                items = s.events[int(query["after"][0]):][:100]
            return self.respond({"items": items, "nextCursor": str(len(s.events))})
        if path.startswith(BASE + "/messages/"):
            return self.respond(s.messages[path.split("/")[-1]])
        if path.startswith(BASE + "/threads/"):
            thread = path.split("/")[-1]
            return self.respond({"id": thread, "accountId": "acct",
                                 "kind": "group" if thread == GROUP else "direct",
                                 "lastMessage": {"id": s.latest.get(thread)}})
        if path == BASE + "/sends/by-idempotency-key":
            s.lookups.append(query["key"][0])
            if s.lookups[-1] != s.sent[-1][0]:
                return self.respond({}, 404)
            return self.respond(s.receipt)
        self.respond({}, 404)

    def do_POST(self):
        s = self.server
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/v1/chat/completions":
            if self.headers.get("Authorization") != "Bearer synthetic-model":
                return self.respond({}, 401)
            s.model.append(data["messages"])
            if s.on_model:
                s.on_model()
            return self.respond({"choices": [{"message": {"role": "assistant", "content": s.answer}}]})
        s.posts.append(self.path)
        if self.path != BASE + "/sends" or self.headers.get("Authorization") != "Bearer synthetic-token":
            return self.respond({}, 403)
        key = self.headers.get("Idempotency-Key")
        s.sent.append((key, data))
        s.receipt = {"state": s.send_state, "accountId": "acct", "destination": data["threadId"]}
        if s.lose_response:
            self.close_connection = True
            return
        self.respond(s.receipt, 202)


class Channel(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.root = self.home / "agent-wechat"
        s = self.s = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.addCleanup(s.server_close)
        self.addCleanup(s.shutdown)
        threading.Thread(target=s.serve_forever, args=(0.02,), daemon=True).start()
        s.events, s.messages, s.latest = [], {}, {}
        s.sent, s.lookups, s.reads, s.posts, s.model = [], [], [], [], []
        s.answer, s.on_model, s.send_state = ANSWER, None, "accepted"
        s.expired = s.lose_response = False
        s.account = {"id": "acct", "ownUsername": "me", "authenticated": True, "connection": "online"}
        url = f"http://127.0.0.1:{s.server_port}/v1"
        self.env = dict(MOSU_HOME=tmp.name, MOSU_LLM_API_KEY="synthetic-model",
                        MOSU_LLM_BASE_URL=url, MOSU_LLM_MODEL="fixture", PATH=os.environ["PATH"])
        self.cmd("init")
        self.config = json.loads((self.root / "config.json").read_text())
        self.assertFalse(self.config["allow_send"])
        self.config.update(port=s.server_port, account_id="acct", own_username="me",
                           direct_ids=[DM], group_ids=[GROUP], model_endpoint=url)
        self.configure()
        token = self.root / "token"
        token.write_text("synthetic-token\n")
        token.chmod(0o600)

    def configure(self, **overrides):
        self.config.update(overrides)
        (self.root / "config.json").write_text(json.dumps(self.config))

    def cmd(self, *args, ok=True):
        proc = subprocess.run([BIN, "-f", "json", "wechat", "agent", *args],
                              capture_output=True, env=self.env, text=True, timeout=15)
        self.assertEqual(proc.returncode == 0, ok, (args, proc.stderr, proc.stdout))
        for secret in ("synthetic-model", "synthetic-token", BODY, ANSWER):
            self.assertNotIn(secret, proc.stdout + proc.stderr)
        return proc.stdout if ok else proc.stderr

    def tick(self, ok=True, send=True):
        result = self.cmd("run", "--once", *(["--send"] if send else []), ok=ok)
        return json.loads(result) if ok else result

    def start(self, **config):
        self.configure(allow_send=True, **config)
        self.tick()

    def event(self, thread=DM, sender=None, **changes):
        s = self.s
        cursor = str(len(s.events) + 1)
        mid = "m:" + cursor
        s.events.append({"kind": "message.committed", "accountId": "acct", "createdAt": stamp(),
                         "cursor": cursor, "data": {"threadId": thread, "messageId": mid,
                                                    "origin": "live", "direction": "incoming"}})
        s.messages[mid] = dict(id=mid, threadId=thread, accountId="acct", direction="incoming",
                               senderId=sender or DM, type=1, body=BODY + cursor, createdAt=stamp(),
                               mentions={"state": "known", "self": True, "all": False})
        s.messages[mid].update(changes)
        s.latest[thread] = mid
        return mid

    def test_observe_never_reads_chats_or_calls_models(self):
        self.configure(direct_ids=[], group_ids=[], model_endpoint="")
        self.env.pop("MOSU_LLM_API_KEY")
        report = json.loads(self.cmd("observe", "--seconds", "0"))
        self.assertEqual(report["agent_online_samples"], 1)
        self.assertFalse(report["official_client_verified"])
        self.s.account["connection"] = "disconnected"
        self.assertIn("掉线", self.cmd("observe", "--seconds", "0", ok=False))
        self.assertEqual(self.s.reads, [BASE, BASE])
        self.assertFalse(self.s.posts or self.s.model)

    def test_disabled_preview_and_mode_switch(self):
        self.cmd("init", ok=False)
        self.cmd("check")
        self.event()
        self.tick(ok=False)
        self.assertEqual(self.tick(send=False)["previews"], 0)
        self.event()
        self.assertEqual(self.tick(send=False)["previews"], 1)
        self.event(GROUP)
        self.start()
        self.assertEqual(len(self.s.model), 1)
        self.assertEqual(self.s.posts, [])

    def test_direct_group_dedup_cooldown_and_private_state(self):
        self.start()
        self.event()
        self.event(GROUP)
        state = self.tick()
        self.assertEqual(state["accepted"], 2)
        self.assertEqual([data for _, data in self.s.sent],
                         [{"threadId": thread, "text": ANSWER} for thread in (DM, GROUP)])
        self.assertEqual(len({key for key, _ in self.s.sent if key}), 2)
        self.s.events.append(dict(self.s.events[0], cursor="3"))
        self.event(GROUP)
        self.assertEqual(self.tick()["skipped"], 2)
        self.assertEqual(len(self.s.model), 2)
        for name in ("status.json", "checkpoint.json"):
            path = self.root / name
            self.assertEqual(path.stat().st_mode & 0o077, 0)
            for private in ("synthetic-token", "synthetic-model", BODY, ANSWER):
                self.assertNotIn(private, path.read_text())

    def test_reject_before_model(self):
        self.start()
        self.event("stranger")
        self.event()
        self.s.events[-1]["data"]["origin"] = "catchup"
        self.event()
        self.s.events[-1]["data"]["direction"] = "outgoing"
        self.event()
        self.s.events[-1]["createdAt"] = "2001-01-01T00:00:00Z"
        for thread, change in [
            (DM, dict(direction="outgoing")),
            (DM, dict(createdAt="2001-01-01T00:00:00Z")),
            (DM, dict(sender="me")),
            (DM, dict(type=3)),
            (DM, dict(body=None)),
            (DM, dict(recall={"by": DM})),
            (DM, dict(accountId="other")),
            (GROUP, dict(mentions={"state": "unknown", "self": True, "all": False})),
            (GROUP, dict(mentions={"state": "known", "self": True, "all": True})),
            (GROUP, dict(body="@我", mentions={"state": "known", "self": False, "all": False})),
        ]:
            with self.subTest(thread=thread, change=change):
                self.event(thread, **change)
                self.assertEqual(self.tick()["skipped"], len(self.s.events))
        self.assertEqual(self.s.model, [])
        self.assertEqual(self.s.posts, [])
        for i in range(1, 5):
            self.assertNotIn(BASE + "/messages/m:" + str(i), self.s.reads)

    def test_config_revoked_before_send(self):
        self.start()
        self.event()
        self.s.on_model = lambda: self.configure(allow_send=False)
        self.assertIn("配置已修改", self.tick(ok=False))
        self.assertEqual(self.s.posts, [])

    def test_failed_delivery_is_not_accepted(self):
        self.start()
        self.s.send_state = "failed"
        self.event()
        self.assertEqual(self.tick()["declined"], 1)
        self.assertEqual(self.tick()["accepted"], 0)
        self.assertEqual(len(self.s.posts), 1)

    def test_permissions_binding_and_auth_loss(self):
        self.start()
        self.event()
        self.s.account["authenticated"] = False
        self.assertIn("掉线", self.tick(ok=False))
        self.s.account.update(authenticated=True, ownUsername="other")
        self.assertIn("不符", self.tick(ok=False))
        (self.root / "token").chmod(0o644)
        self.assertIn("0600", self.tick(ok=False))
        self.configure(model_endpoint="https://example.invalid")
        self.assertIn("model_endpoint", self.tick(ok=False))
        self.assertFalse(self.s.model or self.s.posts)

    def test_pending_restart_and_lost_response(self):
        self.start()
        self.s.send_state = "queued"
        self.event()
        self.assertIn("等待", self.tick(ok=False))
        self.s.receipt["state"] = "accepted"
        self.assertEqual(self.tick()["accepted"], 1)
        self.s.lose_response = True
        self.event(GROUP)
        self.assertIn("未知", self.tick(ok=False))
        self.s.receipt["state"] = "accepted"
        self.assertEqual(self.tick()["accepted"], 2)
        self.assertEqual(self.s.lookups, [k for k, _ in self.s.sent])
        self.assertEqual(len(self.s.posts), 2)

    def test_unknown_outcome_blocks_new_sends(self):
        self.start()
        self.s.send_state = "needs_review"
        self.event()
        self.tick(ok=False)
        self.event(GROUP)
        self.tick(ok=False)
        self.cmd("acknowledge-review")
        self.tick()
        self.assertEqual(len(self.s.sent), 1)

    def test_pause_and_expired_cursor_drop_backlog(self):
        self.start()
        self.cmd("pause")
        self.event()
        self.assertIn("暂停", self.tick(ok=False))
        self.cmd("resume")
        self.tick()
        self.event(GROUP)
        self.s.expired = True
        self.assertIn("游标", self.tick(ok=False))
        self.tick()
        self.assertFalse(self.s.model or self.s.posts)

    def test_fail_closed_during_generation(self):
        self.start()
        self.event()
        self.s.on_model = lambda: self.cmd("pause")
        self.assertIn("暂停", self.tick(ok=False))
        self.cmd("resume")
        self.tick()
        self.event(GROUP)
        self.s.on_model = lambda: self.s.latest.update({GROUP: "manual-reply"})
        self.tick()
        self.assertEqual(len(self.s.model), 2)
        self.assertEqual(self.s.posts, [])

    def test_recall_and_auth_change_during_generation(self):
        self.start()
        mid = self.event()
        self.s.on_model = lambda: self.s.messages[mid].update(recall={"by": DM})
        self.tick()
        self.event(GROUP)
        self.s.on_model = lambda: self.s.account.update(authenticated=False)
        self.assertIn("掉线", self.tick(ok=False))
        self.assertEqual(self.s.posts, [])

    def test_model_rejected_and_hourly_cap(self):
        self.start(max_per_hour=1)
        self.s.answer = "好" * 300
        self.event()
        self.assertIn("生成失败", self.tick(ok=False))
        self.event(GROUP)
        self.s.answer = ANSWER
        self.assertEqual(self.tick()["declined"], 1)
        self.assertEqual(self.s.posts, [])

    def test_background_context_lock_and_shutdown(self):
        self.configure(allow_send=True, cooldown_secs=1)
        p = subprocess.Popen([BIN, "wechat", "agent", "run", "--send"], env=self.env,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        def wait_for(pred):
            deadline = time.monotonic() + 12
            while time.monotonic() < deadline:
                if pred():
                    return
                time.sleep(0.05)
            self.fail("worker timeout")
        try:
            wait_for(lambda: (self.root / "status.json").exists())
            self.assertIn("运行锁", self.tick(ok=False))
            self.event()
            wait_for(lambda: len(self.s.sent) == 1)
            self.event()
            self.event(GROUP)
            wait_for(lambda: len(self.s.sent) == 3)
            self.assertEqual([m["content"] for m in self.s.model[1] if m["role"] != "system"],
                             [BODY + "1", ANSWER, BODY + "2"])
            self.assertEqual([m["content"] for m in self.s.model[2] if m["role"] != "system"],
                             [BODY + "3"])
        finally:
            p.terminate()
            stdout, stderr = p.communicate(timeout=5)
        self.assertEqual(p.returncode, 0, stderr)
        self.assertNotIn(BODY, stdout + stderr)
        self.assertFalse(json.loads(self.cmd("status"))["running"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
