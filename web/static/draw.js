// SPDX-License-Identifier: AGPL-3.0-only
import init, { Sheet } from "./chart.js";

let chart;
self.onmessage = async ({ data }) => {
  const { operation, id, mode, divisions, start, end } = data;
  try {
    if (operation === "load") {
      await init();
      chart = new Sheet(data.text);
      self.postMessage({ id, info: JSON.parse(chart.index()) });
      return;
    }
    const bytes = operation === "save"
      ? chart.png(mode, divisions)
      : chart.strip(start, end, mode, divisions);
    self.postMessage({ id, bytes }, [bytes.buffer]);
  } catch (e) {
    self.postMessage({ id, error: String(e.message || e) });
  }
};
