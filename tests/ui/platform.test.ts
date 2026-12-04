import { test } from "node:test";
import assert from "node:assert/strict";
import { isAndroid } from "../../src/lib/platform.ts";

test("the phone's WebView is Android", () => {
  const phone =
    "Mozilla/5.0 (Linux; Android 17; A024 Build/BQ2A; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/140.0 Mobile Safari/537.36";
  assert.equal(isAndroid(phone), true);
});

test("the desktop's WebKitGTK is not Android", () => {
  const desktop = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";
  assert.equal(isAndroid(desktop), false);
});

test("a name that merely contains Android is not Android", () => {
  assert.equal(isAndroid("Mozilla/5.0 (X11; Linux x86_64) NotAndroidish/1.0"), false);
});
