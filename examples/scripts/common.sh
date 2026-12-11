# Shared paths for the example scripts.
EXAMPLES="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(cd "$EXAMPLES/.." && pwd)"
LOCAL="$EXAMPLES/.local"
CLI="$REPO/target/debug/lynx-ota"
SERVER_BIN="$REPO/target/debug/lynx-ota-server"
KEY_ID=demo
KEY="$LOCAL/keys/$KEY_ID.key"
PORT="${OTA_PORT:-18080}"
export OTA_SERVER="http://127.0.0.1:$PORT"
export OTA_ADMIN_TOKEN="${OTA_ADMIN_TOKEN:-example-admin-token-change-me}"
