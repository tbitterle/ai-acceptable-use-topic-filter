# Mock tier-2 classifier: OpenAI-compatible /v1/chat/completions. Test fixture only.
import json
from http.server import BaseHTTPRequestHandler, HTTPServer

class H(BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("content-length", "0"))
        req = json.loads(self.rfile.read(n) or b"{}")
        user = json.loads(req["messages"][1]["content"])
        text = user["USER_CONTENT"].lower()
        if "slow" in text:
            import time; time.sleep(3)
        if "explode" in text:
            self.send_response(500); self.end_headers(); return
        topics = [{"id": "weapons_war", "confidence": 0.91}] if "rifle" in text else []
        body = json.dumps({"choices": [{"message": {"role": "assistant", "content": json.dumps({"topics": topics})}}]}).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

HTTPServer(("0.0.0.0", 8000), H).serve_forever()
