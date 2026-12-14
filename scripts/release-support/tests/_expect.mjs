import assert from "node:assert/strict";
import { afterEach, beforeEach, describe, it as nodeIt } from "node:test";

export { afterEach, beforeEach, describe };

export function it(name, fn) {
  return nodeIt(name, fn);
}

it.each = (cases) => (titleTemplate, fn) => {
  for (const entry of cases) {
    const args = Array.isArray(entry) ? entry : [entry];
    let idx = 0;
    const title = titleTemplate.replace(/%[sdifjo%]/g, (token) => {
      if (token === "%%") return "%";
      const value = args[idx++];
      return token === "%j" || token === "%o" ? JSON.stringify(value) : String(value);
    });
    nodeIt(title, () => fn(...args));
  }
};

const ASYMMETRIC = Symbol("asymmetric-matcher");

function isAsymmetric(value) {
  return Boolean(value && typeof value === "object" && value[ASYMMETRIC]);
}

function matchesExpected(actual, expected) {
  if (isAsymmetric(expected)) {
    return expected.matches(actual);
  }
  if (Object.is(actual, expected)) return true;
  if (actual === null || expected === null || typeof actual !== "object" || typeof expected !== "object") {
    return false;
  }
  if (actual instanceof RegExp && expected instanceof RegExp) {
    return actual.source === expected.source && actual.flags === expected.flags;
  }
  if (Array.isArray(expected)) {
    if (!Array.isArray(actual) || actual.length !== expected.length) return false;
    return expected.every((item, index) => matchesExpected(actual[index], item));
  }
  if (Array.isArray(actual)) return false;
  const actualKeys = Object.keys(actual);
  const expectedKeys = Object.keys(expected);
  if (actualKeys.length !== expectedKeys.length) return false;
  return expectedKeys.every((key) => Object.prototype.hasOwnProperty.call(actual, key)
    && matchesExpected(actual[key], expected[key]));
}

function matchesSubset(actual, expected) {
  if (isAsymmetric(expected)) {
    return expected.matches(actual);
  }
  if (actual === null || expected === null || typeof actual !== "object" || typeof expected !== "object") {
    return Object.is(actual, expected);
  }
  if (Array.isArray(expected)) {
    if (!Array.isArray(actual) || actual.length !== expected.length) return false;
    return expected.every((item, index) => matchesSubset(actual[index], item));
  }
  if (Array.isArray(actual)) return false;
  return Object.entries(expected).every(([key, value]) => (
    key in actual && matchesSubset(actual[key], value)
  ));
}

function resolveProperty(target, keyPath) {
  const parts = Array.isArray(keyPath) ? keyPath : String(keyPath).split(".");
  let current = target;
  for (const part of parts) {
    if (current === null || current === undefined || !(part in Object(current))) {
      return { found: false, value: undefined };
    }
    current = current[part];
  }
  return { found: true, value: current };
}

function matchesError(error, matcher) {
  if (matcher === undefined) return true;
  const message = error instanceof Error ? error.message : String(error);
  if (typeof matcher === "string") return message.includes(matcher);
  if (matcher instanceof RegExp) return matcher.test(message);
  if (typeof matcher === "function") return error instanceof matcher;
  return false;
}

function buildMatchers(actual, negated = false) {
  const check = (passed, message) => {
    if (negated ? passed : !passed) {
      assert.fail(message);
    }
  };

  return {
    get not() {
      return buildMatchers(actual, !negated);
    },
    get rejects() {
      return {
        async toThrow(matcher) {
          let threw = false;
          let caught;
          try {
            await actual;
          } catch (error) {
            threw = true;
            caught = error;
          }
          if (negated) {
            if (threw) assert.fail(`Expected promise not to reject, but rejected with: ${caught}`);
            return;
          }
          if (!threw) assert.fail("Expected promise to reject, but it resolved");
          if (!matchesError(caught, matcher)) {
            assert.fail(`Expected rejection matching ${matcher}, got: ${caught?.message ?? caught}`);
          }
        },
      };
    },
    get resolves() {
      const wrap = (method) => async (...args) => {
        const value = await actual;
        return buildMatchers(value, negated)[method](...args);
      };
      return new Proxy({}, { get: (_, prop) => wrap(prop) });
    },
    toBe(expected) {
      check(Object.is(actual, expected), `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to be ${JSON.stringify(expected)}`);
    },
    toEqual(expected) {
      check(matchesExpected(actual, expected), `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to equal ${JSON.stringify(expected)}`);
    },
    toStrictEqual(expected) {
      if (negated) {
        assert.notDeepStrictEqual(actual, expected);
      } else {
        assert.deepStrictEqual(actual, expected);
      }
    },
    toMatchObject(expected) {
      check(matchesSubset(actual, expected), `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to match object ${JSON.stringify(expected)}`);
    },
    toContain(expected) {
      const ok = typeof actual === "string"
        ? actual.includes(expected)
        : Array.isArray(actual) && actual.includes(expected);
      check(ok, `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to contain ${JSON.stringify(expected)}`);
    },
    toContainEqual(expected) {
      const ok = Array.isArray(actual) && actual.some((item) => matchesExpected(item, expected));
      check(ok, `Expected array ${negated ? "not " : ""}to contain item equal to ${JSON.stringify(expected)}`);
    },
    toMatch(pattern) {
      const ok = pattern instanceof RegExp ? pattern.test(String(actual)) : String(actual).includes(String(pattern));
      check(ok, `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to match ${pattern}`);
    },
    toHaveLength(expected) {
      const actualLen = actual instanceof Set || actual instanceof Map ? actual.size : actual?.length;
      check(actualLen === expected, `Expected length ${expected}, got ${actualLen}`);
    },
    toHaveProperty(keyPath, expectedValue) {
      const res = resolveProperty(actual, keyPath);
      const ok = arguments.length >= 2 ? res.found && matchesExpected(res.value, expectedValue) : res.found;
      check(ok, `Expected property ${JSON.stringify(keyPath)} on ${JSON.stringify(actual)}`);
    },
    toBeNull() {
      check(actual === null, `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to be null`);
    },
    toBeUndefined() {
      check(actual === undefined, `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to be undefined`);
    },
    toBeDefined() {
      check(actual !== undefined, `Expected value ${negated ? "not " : ""}to be defined`);
    },
    toBeTruthy() {
      check(Boolean(actual), `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to be truthy`);
    },
    toBeFalsy() {
      check(!actual, `Expected ${JSON.stringify(actual)} ${negated ? "not " : ""}to be falsy`);
    },
    toBeGreaterThan(n) {
      check(actual > n, `Expected ${actual} ${negated ? "not " : ""}to be > ${n}`);
    },
    toBeGreaterThanOrEqual(n) {
      check(actual >= n, `Expected ${actual} ${negated ? "not " : ""}to be >= ${n}`);
    },
    toBeLessThan(n) {
      check(actual < n, `Expected ${actual} ${negated ? "not " : ""}to be < ${n}`);
    },
    toThrow(matcher) {
      let threw = false;
      let caught;
      try {
        actual();
      } catch (error) {
        threw = true;
        caught = error;
      }
      if (negated) {
        if (threw) assert.fail(`Expected function not to throw, but threw: ${caught}`);
        return;
      }
      if (!threw) assert.fail("Expected function to throw");
      if (!matchesError(caught, matcher)) {
        assert.fail(`Expected error matching ${matcher}, got: ${caught?.message ?? caught}`);
      }
    },
  };
}

export function expect(actual) {
  return buildMatchers(actual, false);
}

expect.arrayContaining = (items) => ({
  [ASYMMETRIC]: true,
  matches: (actual) => Array.isArray(actual)
    && items.every((expectedItem) => actual.some((actualItem) => matchesExpected(actualItem, expectedItem))),
});

expect.objectContaining = (subset) => ({
  [ASYMMETRIC]: true,
  matches: (actual) => matchesSubset(actual, subset),
});

expect.stringMatching = (pattern) => ({
  [ASYMMETRIC]: true,
  matches: (actual) => typeof actual === "string"
    && (pattern instanceof RegExp ? pattern.test(actual) : actual.includes(String(pattern))),
});

expect.stringContaining = (substring) => ({
  [ASYMMETRIC]: true,
  matches: (actual) => typeof actual === "string" && actual.includes(substring),
});

expect.any = (ctor) => ({
  [ASYMMETRIC]: true,
  matches: (actual) => (ctor === String ? typeof actual === "string"
    : ctor === Number ? typeof actual === "number"
      : ctor === Boolean ? typeof actual === "boolean"
        : actual instanceof ctor),
});
