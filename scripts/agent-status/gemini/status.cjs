// Hook stdout belongs to the agent. Never send a response, prompt or tool arguments
// to the terminal, and never return an authorization decision.
const fs = require("node:fs");
const { isatty } = require("node:tty");

async function report() {
  const event = process.argv[2];
  const app = process.argv[3] === "copilot" ? "copilot" : "gemini";
  const enabled = process.env.OXIDETERM_TERM === "true";
  let notification = "";
  // Drain the pipe even when disabled. Only Notification needs a discriminator.
  for await (const chunk of process.stdin) {
    if (enabled && event === "notification" && notification.length <= 65536) {
      notification += chunk;
    }
    chunk.fill(0);
  }
  if (!enabled) return;
  let state = event;
  if (event === "notification") {
    if (notification.length > 65536 || JSON.parse(notification).notification_type !== "ToolPermission") return;
    state = "blocked:kind=permission";
  } else if (!["working", "done", "error", "clear"].includes(event)) {
    return;
  }
  const fd = fs.openSync(process.platform === "win32" ? "CONOUT$" : "/dev/tty", "r+");
  try {
    if (isatty(fd)) fs.writeSync(fd, `\x1b]7501;app=${app}:state=${state}\x07`);
  } finally {
    fs.closeSync(fd);
  }
}

// Missing controlling terminals and malformed notifications must not block a turn.
const finish = () => process.stdout.write("{}\n");
report().then(finish, finish);
