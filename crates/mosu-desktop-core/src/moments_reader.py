"""One local media item, using the account's own supplied media metadata."""
import sys

def offline(event, args):
    if event.startswith(("socket.", "subprocess.")) or event == "os.system":
        raise PermissionError("offline reader")

sys.addaudithook(offline)
sys.path.insert(0, sys.argv[1])
from agent_wechat.sns_media import decrypt_stream

key = sys.stdin.buffer.readline(32).strip().decode("ascii")
if not key.isdecimal() or key == "0":
    sys.exit(1)
data = sys.stdin.buffer.read()
sys.stdout.buffer.write(decrypt_stream(data, key, video=sys.argv[2] == "video"))
