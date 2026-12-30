import json, os, subprocess, sys, time, urllib.request, urllib.error, shutil
import websocket

BASE = "http://127.0.0.1:18765"
TTYA = "/tmp/getlog_ttyA"
TTYB = "/tmp/getlog_ttyB"
LOGDIR = "/tmp/getlog_e2e_logs"
CFG = "/tmp/getlog_e2e_config.json"

for p in (TTYA, TTYB, CFG):
    if os.path.exists(p):
        os.remove(p)
shutil.rmtree(LOGDIR, ignore_errors=True)

def api(path, method="GET", body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(BASE + "/api" + path, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            return json.loads(r.read().decode())
    except urllib.error.HTTPError as e:
        raise RuntimeError(f"HTTP {e.code} {path}: {e.read().decode()}")

def wait_ready():
    for _ in range(50):
        try:
            return api("/health")
        except Exception:
            time.sleep(0.1)
    raise RuntimeError("服务未就绪")

socat = subprocess.Popen(["socat", "-d", "-d",
                          f"pty,raw,echo=0,link={TTYA}",
                          f"pty,raw,echo=0,link={TTYB}"],
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.environ.get("GETLOG_BIN") or next(
    (p for p in [os.path.join(ROOT, "target", "release", "getlog"),
                 os.path.join(ROOT, "target", "release", "getlog.exe"),
                 os.path.join(ROOT, "dist", "getlog-linux-x64")]
     if os.path.exists(p)), "getlog")
server = subprocess.Popen([BIN, "serve", "--port", "18765", "--no-open", "--config", CFG],
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
try:
    for _ in range(50):
        if os.path.exists(TTYA) and os.path.exists(TTYB):
            break
        time.sleep(0.1)
    else:
        raise RuntimeError("虚拟串口未创建")
    h = wait_ready()
    assert h["ok"] and h["version"] == "1.1.0", h
    print("1. health ok:", h)

    with urllib.request.urlopen(BASE + "/", timeout=5) as r:
        html = r.read().decode()
    assert "GetLog" in html and "接上，收发它。" not in html
    print("2. embedded web ok, bytes:", len(html))

    ports = api("/ports")
    assert isinstance(ports, list)
    print("3. ports ok:", len(ports))

    cfg = api("/config")
    assert cfg["display"]["timestamp_format"] == "DateTimeMs", cfg["display"]
    assert cfg["log"]["filename_pattern"] == "%PORT_%Y-%m-%d_%H-%M-%S.log", cfg["log"]
    assert cfg["port"]["baud_rate"] == 115200
    cfg = api("/config", "PUT", {
        "display": dict(cfg["display"], timestamp_format="DateTimeMs"),
        "highlights": [{"id": "e", "keyword": "ERROR", "color": "#BA1A1A", "enabled": True, "regex": False, "case_sensitive": False}],
        "send": dict(cfg["send"], line_ending="CrLf", format="Text"),
    })
    assert cfg["highlights"][0]["color"] == "#BA1A1A"
    print("4. config ok")

    st = api("/connect", "POST", {"name": TTYA, "baud_rate": 115200, "data_bits": "Eight",
                                  "stop_bits": "One", "parity": "None", "flow_control": "None", "timeout_ms": 20})
    assert st["connected"] and st["port"] == TTYA, st
    print("5. connect ok:", st["settings"]["baud_rate"])

    fd = os.open(TTYB, os.O_RDWR | os.O_NOCTTY)
    sent = api("/send", "POST", {"data": "AT+GMR", "format": "Text"})
    assert bytes(sent["raw"]) == b"AT+GMR\r\n", sent
    got = os.read(fd, 64)
    assert got == b"AT+GMR\r\n", got
    print("6. text send ok:", sent["hex"])

    os.write(fd, b"ERROR: sensor fail\r\nOK\r\n")
    time.sleep(0.4)
    frames = api("/frames?limit=50")
    texts = [f["text"] for f in frames]
    assert "ERROR: sensor fail" in texts and "OK" in texts, texts
    err_frame = next(f for f in frames if f["text"] == "ERROR: sensor fail")
    assert err_frame["timestamp_text"], err_frame
    import re as _re
    assert _re.match(r"^\[\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}\]$", err_frame["timestamp_text"]), err_frame["timestamp_text"]
    assert err_frame["highlights"] and err_frame["highlights"][0]["color"] == "#BA1A1A", err_frame
    print("7. receive + timestamp + highlight ok:", err_frame["timestamp_text"], err_frame["highlights"])

    sent_hex = api("/send", "POST", {"data": "01 03 00 00 00 02", "format": "Hex"})
    assert bytes(sent_hex["raw"]) == bytes([1, 3, 0, 0, 0, 2]), sent_hex
    assert os.read(fd, 16) == bytes([1, 3, 0, 0, 0, 2])
    print("8. hex send ok:", sent_hex["hex"])

    # 过滤生效（不影响日志）
    cfg = api("/config", "PUT", {
        "filter": {"enabled": True, "mode": "Exclude", "keywords": ["ERROR"], "case_sensitive": False, "regex": False},
        "log": dict(cfg["log"], enabled=True, dir=LOGDIR, include_tx=False, timestamp_each_line=True),
    })
    ls = api("/log/start", "POST", {"dir": LOGDIR})
    assert ls["active"] and ls["file_path"].startswith(LOGDIR), ls
    os.write(fd, b"ERROR: should still be logged\r\n")
    time.sleep(0.4)
    frames = api("/frames?limit=50")
    assert not any(f["text"] == "ERROR: should still be logged" for f in frames), "过滤未生效"
    logs = [os.path.join(LOGDIR, x) for x in os.listdir(LOGDIR)]
    assert len(logs) == 1, logs
    assert logs[0].endswith(".log") and not logs[0].endswith(".txt"), logs
    assert _re.match(r"^_tmp_getlog_ttyA_\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}\.log$", os.path.basename(logs[0])), logs[0]
    content = open(logs[0], encoding="utf-8").read()
    assert "ERROR: should still be logged" in content and "[20" in content, content
    print("9. filter + independent log ok:", os.path.basename(logs[0]))

    api("/config", "PUT", {"filter": {"enabled": False, "mode": "Exclude", "keywords": [], "case_sensitive": False, "regex": False}})
    # 常用命令
    p = api("/presets", "POST", {"title": "AT+RST", "description": "重启模块 · 延时 50 ms", "content": "AT+RST",
                                 "format": "Text", "delay_ms": 50, "pinned": True, "enabled": True, "order": 0})
    got = api("/presets/" + p["id"] + "/send", "POST")
    assert bytes(got["raw"]) == b"AT+RST\r\n"
    assert os.read(fd, 64) == b"AT+RST\r\n"
    p2 = api("/presets/" + p["id"], "PUT", {"description": "已更新"})
    assert p2["description"] == "已更新"
    print("10. presets CRUD + send ok")

    # 定时发送
    before = api("/status")["tx_bytes"]
    api("/timer/start", "POST", {"interval_ms": 60, "repeat": 3, "request": {"data": "T", "format": "Text"}})
    time.sleep(0.5)
    after = api("/status")["tx_bytes"]
    assert after - before == 9, (before, after)
    api("/timer/stop", "POST")
    print("11. timer send ok, tx delta:", after - before)

    # WebSocket 实时流
    ws = websocket.create_connection("ws://127.0.0.1:18765/ws", timeout=5)
    snap = json.loads(ws.recv())
    assert snap["type"] == "snapshot" and snap["status"]["connected"], snap["type"]
    os.write(fd, b"WSHELLO\r\n")
    found = False
    for _ in range(10):
        m = json.loads(ws.recv())
        if m["type"] == "frame" and m["frame"]["text"] == "WSHELLO":
            found = True
            break
    assert found, "WS 未收到实时帧"
    ws.close()
    print("12. websocket live stream ok")

    # 导出与统计
    export = urllib.request.urlopen(BASE + "/api/export?format=text", timeout=5).read().decode()
    assert "AT+GMR" in export and "WSHELLO" in export
    st = api("/status")
    assert st["rx_bytes"] > 0 and st["duration_secs"] >= 0 and "rx_rate_bps" in st
    print("13. export + stats ok:", st["rx_bytes"], "B rx,", st["tx_bytes"], "B tx")

    # 外部 filter.json 导入 / 导出（字段与常见串口日志工具一致）
    filter_sample = json.dumps([
        {"name": "开机", "is_enable": True, "text": "power on", "foreground": "#000000",
         "background": "#00ff7f", "is_case_sensitive": False, "is_regex": False,
         "log_analyze_option": {"title": "开机", "analyze_type": 1,
                                 "bytes_regex": r"\[((?:[0-9a-fA-F]{2} )+)\]?", "bytes_details": []}},
        {"name": "app设置", "is_enable": False, "text": "APP set", "foreground": "#000000",
         "background": "#40e0d0", "is_case_sensitive": True, "is_regex": False,
         "log_analyze_option": {"title": "app设置", "analyze_type": 1,
                                 "bytes_regex": r"\[((?:[0-9a-fA-F]{2} )+)\]?", "bytes_details": []}},
    ], ensure_ascii=False)
    imp = api("/highlights/import", "POST", {"data": filter_sample})
    assert imp["ok"] and imp["imported"] == 2, imp
    assert imp["highlights"][0]["name"] == "开机" and imp["highlights"][0]["background"] == "#00ff7f", imp
    assert imp["highlights"][1]["enabled"] is False and imp["highlights"][1]["case_sensitive"] is True, imp
    exp_resp = urllib.request.urlopen(BASE + "/api/highlights/export", timeout=5)
    assert "filter.json" in exp_resp.headers.get("Content-Disposition", ""), exp_resp.headers
    exported = json.loads(exp_resp.read().decode())
    assert len(exported) == 2 and exported[0]["text"] == "power on", exported
    assert exported[0]["foreground"] == "#000000" and exported[0]["background"] == "#00ff7f", exported
    assert exported[0]["log_analyze_option"]["analyze_type"] == 1, exported
    assert exported[1]["is_enable"] is False and exported[1]["is_case_sensitive"] is True, exported
    # 导入后的规则立即参与高亮渲染（带背景色）
    os.write(fd, b"power on now\r\n")
    time.sleep(0.4)
    frames = api("/frames?limit=20")
    f = next(x for x in frames if x["text"] == "power on now")
    assert f["highlights"] and f["highlights"][0]["background"] == "#00ff7f", f["highlights"]
    assert f["highlights"][0]["color"] == "#000000"
    print("14. filter.json import/export ok:", len(exported), "rules")

    api("/disconnect", "POST")
    api("/log/stop", "POST")
    os.close(fd)
    print("\nALL E2E CHECKS PASSED")
finally:
    server.terminate()
    socat.terminate()
    try:
        out, _ = server.communicate(timeout=3)
        if out.strip():
            print("--- server output ---\n" + out[-1500:])
    except Exception:
        server.kill()
    socat.wait(timeout=3)
