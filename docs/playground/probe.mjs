import { chromium } from "playwright";
import { serve } from "./tests/server.mjs";
const server = await serve();
const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
await page.addInitScript(() => {
  const W = Worker;
  window.Worker = class extends W {
    constructor(...a) { super(...a); this.addEventListener("message", (e) => console.log("<-", JSON.stringify(e.data).slice(0, 160))); this.addEventListener("error", (e) => console.log("werr", e.message)); }
    postMessage(m) { console.log("->", JSON.stringify(m).slice(0, 100)); super.postMessage(m); }
  };
});
let n = 0;
page.on("console", (m) => n++ < 60 && console.log(Date.now() % 100000, m.text()));
await page.goto(server.url);
await page.waitForTimeout(6000);
console.log("total messages", n);
await browser.close(); await server.close();
