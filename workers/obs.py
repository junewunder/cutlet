# /// script
# requires-python = ">=3.11"
# dependencies = ["websockets>=15,<17"]
# ///
"""Control OBS on the local Fedora Flatpak installation."""
import argparse
import base64
import hashlib
import json
import time
from pathlib import Path

from websockets.sync.client import connect


def digest(value):
    return base64.b64encode(hashlib.sha256(value.encode()).digest()).decode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["status", "start", "stop"])
    args = parser.parse_args()
    config = Path.home() / ".var/app/com.obsproject.Studio/config/obs-studio/plugin_config/obs-websocket/config.json"
    settings = json.loads(config.read_text())
    with connect(f"ws://127.0.0.1:{settings['server_port']}", proxy=None, open_timeout=4) as ws:
        def receive():
            return json.loads(ws.recv(timeout=10))

        auth = receive()["d"]["authentication"]
        secret = digest(settings["server_password"] + auth["salt"])
        ws.send(json.dumps({"op": 1, "d": {
            "rpcVersion": 1, "eventSubscriptions": 0,
            "authentication": digest(secret + auth["challenge"]),
        }}))
        if receive()["op"] != 2:
            raise SystemExit("OBS identification failed")

        def request(name):
            ws.send(json.dumps({"op": 6, "d": {"requestType": name, "requestId": name}}))
            reply = receive()["d"]
            if not reply["requestStatus"]["result"]:
                raise SystemExit(reply["requestStatus"])
            return reply.get("responseData", {})

        profile = request("GetProfileList")["currentProfileName"]
        collection = request("GetSceneCollectionList")["currentSceneCollectionName"]
        if args.action != "status" and (profile, collection) != ("Cutlet", "Cutlet"):
            raise SystemExit("Select the Cutlet profile and scene collection first")
        if args.action == "start":
            request("StartRecord")
        elif args.action == "stop":
            print(request("StopRecord")["outputPath"])
        # OBS acknowledges start/stop before the output changes state.
        deadline = time.monotonic() + 15
        while True:
            status = request("GetRecordStatus")
            if args.action == "status" or status["outputActive"] == (args.action == "start"):
                break
            if time.monotonic() >= deadline:
                raise SystemExit("OBS did not reach the requested state. Check the OBS window.")
            time.sleep(0.2)
        print(json.dumps(dict(profile=profile, collection=collection, **status)))


if __name__ == "__main__":
    main()
