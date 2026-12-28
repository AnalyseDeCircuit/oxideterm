import { writeSync } from "node:fs";

// Use the interactive client's route, not server events from unrelated sessions.
export default {
  id: "oxideterm-status",
  async tui(api) {
    if (process.env.OXIDETERM_TERM !== "true" || !process.stdout.isTTY) return;
    let current;
    let previous;
    const pending = new Map();
    function publish(state) {
      if (previous === state) return;
      try {
        writeSync(1, `\x1b]7501;app=opencode:state=${state}\x07`);
      } catch {
        // A closing terminal must not interrupt the agent's event handlers.
        return;
      }
      previous = state;
    }
    function update({ type, properties }) {
      const route = api.route.current;
      const selected = route.name === "session" ? route.params.sessionID : undefined;
      if (current !== selected) {
        if (previous) publish("clear");
        pending.clear();
        current = selected;
      }
      if (!current || properties.sessionID !== current) return;
      switch (type) {
        case "session.error":
          pending.clear();
          publish(properties.error?.name === "MessageAbortedError" ? "idle" : "error");
          return;
        case "session.status":
          if (properties.status.type === "idle") {
            pending.clear();
            if (previous === "working" || previous?.startsWith("blocked")) publish("done");
            return;
          }
          break;
        case "permission.asked":
        case "question.asked":
          pending.set(properties.id, type === "permission.asked" ? "permission" : "question");
          break;
        default:
          if (!pending.delete(properties.requestID)) return;
      }
      publish(pending.size ? "blocked:kind=" + pending.values().next().value : "working");
    }
    const unsubscribe = [
      "session.status", "session.error", "permission.asked", "permission.replied",
      "question.asked", "question.replied", "question.rejected",
    ].map(type => api.event.on(type, update));
    api.lifecycle.onDispose(() => {
      for (const off of unsubscribe) off();
      if (previous) publish("clear");
    });
  },
};
