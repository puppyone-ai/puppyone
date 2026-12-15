import assert from "node:assert/strict";

export function assertMatchObject(actual, expected, path = "root") {
  assert.ok(actual !== null && typeof actual === "object", `${path}: expected object, got ${typeof actual}`);
  if (Array.isArray(expected)) {
    assert.ok(Array.isArray(actual), `${path}: expected array`);
    assert.equal(actual.length, expected.length, `${path}: expected array length ${expected.length}, got ${actual.length}`);
    for (let i = 0; i < expected.length; i += 1) {
      assertMatchObject(actual[i], expected[i], `${path}[${i}]`);
    }
    return;
  }
  for (const [key, value] of Object.entries(expected)) {
    assert.ok(key in actual, `${path}: missing key "${key}"`);
    if (value !== null && typeof value === "object" && !(value instanceof RegExp)) {
      assertMatchObject(actual[key], value, `${path}.${key}`);
    } else {
      assert.deepEqual(actual[key], value, `${path}.${key}`);
    }
  }
}

export function createSpy(impl) {
  const calls = [];
  const fn = (...args) => {
    calls.push(args);
    return impl(...args);
  };
  fn.calls = calls;
  return fn;
}
