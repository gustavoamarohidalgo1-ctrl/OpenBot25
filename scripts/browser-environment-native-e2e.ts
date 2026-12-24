import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { BrowserBounds, BrowserEnvironment } from "@openbot/contracts/ipc";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import type { BrowserToolArguments } from "../src/backend/browser-tools";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "empty on fill": {
    environment: {
      viewport: {
        mode: "fill",
        width: 1200,
        height: 800,
        deviceScaleFactor: 1,
        preset: null
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "empty on custom": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1000,
        height: 700,
        deviceScaleFactor: 2,
        preset: "desktop"
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "preset desktop": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1440,
        height: 900,
        deviceScaleFactor: 1,
        preset: "desktop"
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "preset tablet": {
    environment: {
      viewport: {
        mode: "custom",
        width: 820,
        height: 1180,
        deviceScaleFactor: 2,
        preset: "tablet"
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "preset mobile": {
    environment: {
      viewport: {
        mode: "custom",
        width: 390,
        height: 844,
        deviceScaleFactor: 3,
        preset: "mobile"
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "preset fill": {
    environment: {
      viewport: {
        mode: "fill",
        width: 1600,
        height: 900,
        deviceScaleFactor: 1,
        preset: null
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "fill with scale": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1600,
        height: 900,
        deviceScaleFactor: 2,
        preset: null
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "custom preset width only": {
    environment: {
      viewport: {
        mode: "custom",
        width: 800,
        height: 700,
        deviceScaleFactor: 2,
        preset: null
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "explicit size": {
    environment: {
      viewport: {
        mode: "custom",
        width: 500,
        height: 400,
        deviceScaleFactor: 1,
        preset: null
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "scale only on fill": {
    error: "The physical viewport must not exceed 8,388,608 pixels."
  },
  "scale only on custom": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1000,
        height: 700,
        deviceScaleFactor: 0.5,
        preset: "desktop"
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  rounding: {
    environment: {
      viewport: {
        mode: "custom",
        width: 500,
        height: 400,
        deviceScaleFactor: 2,
        preset: "desktop"
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "scheme and motion override": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1000,
        height: 700,
        deviceScaleFactor: 2,
        preset: "desktop"
      },
      colorScheme: "light",
      reducedMotion: false
    }
  },
  "desktop with width": {
    environment: {
      viewport: {
        mode: "custom",
        width: 2000,
        height: 900,
        deviceScaleFactor: 1,
        preset: "desktop"
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "width too small": {
    error: "Viewport dimensions are outside the supported range."
  },
  "height too small": {
    error: "Viewport dimensions are outside the supported range."
  },
  "physical pixels": {
    error: "The physical viewport must not exceed 8,388,608 pixels."
  },
  "scale too large": {
    error: "deviceScaleFactor must be between 0.5 and 4."
  },
  "fill with zero bounds": {
    error: "Viewport dimensions are outside the supported range."
  }
};

type EnvironmentArgs = BrowserToolArguments<"set_environment">;

const fillCurrent: BrowserEnvironment = {
  viewport: { mode: "fill", width: 1200, height: 800, deviceScaleFactor: 1, preset: null },
  colorScheme: "system",
  reducedMotion: false,
};

const customCurrent: BrowserEnvironment = {
  viewport: { mode: "custom", width: 1000, height: 700, deviceScaleFactor: 2, preset: "desktop" },
  colorScheme: "dark",
  reducedMotion: true,
};

const bounds: BrowserBounds = { x: 0, y: 0, width: 1600, height: 900 };

interface EnvironmentCase {
  readonly name: string;
  readonly args: EnvironmentArgs;
  readonly current: BrowserEnvironment;
  readonly bounds: BrowserBounds;
}

function args(overrides: Partial<EnvironmentArgs> = {}): EnvironmentArgs {
  return { tabId: "tab-1", ...overrides };
}

const environmentCases: readonly EnvironmentCase[] = [
  { name: "empty on fill", args: args(), current: fillCurrent, bounds },
  { name: "empty on custom", args: args(), current: customCurrent, bounds },
  { name: "preset desktop", args: args({ preset: "desktop" }), current: fillCurrent, bounds },
  { name: "preset tablet", args: args({ preset: "tablet" }), current: customCurrent, bounds },
  { name: "preset mobile", args: args({ preset: "mobile" }), current: fillCurrent, bounds },
  { name: "preset fill", args: args({ preset: "fill" }), current: customCurrent, bounds },
  { name: "fill with scale", args: args({ preset: "fill", deviceScaleFactor: 2 }), current: fillCurrent, bounds },
  { name: "custom preset width only", args: args({ preset: "custom", width: 800 }), current: customCurrent, bounds },
  { name: "explicit size", args: args({ width: 500, height: 400 }), current: fillCurrent, bounds },
  { name: "scale only on fill", args: args({ deviceScaleFactor: 3 }), current: fillCurrent, bounds },
  { name: "scale only on custom", args: args({ deviceScaleFactor: 0.5 }), current: customCurrent, bounds },
  { name: "rounding", args: args({ width: 500.4, height: 399.6 }), current: customCurrent, bounds },
  {
    name: "scheme and motion override",
    args: args({ colorScheme: "light", reducedMotion: false }),
    current: customCurrent,
    bounds,
  },
  { name: "desktop with width", args: args({ preset: "desktop", width: 2000 }), current: fillCurrent, bounds },
  { name: "width too small", args: args({ width: 100 }), current: customCurrent, bounds },
  { name: "height too small", args: args({ height: 200 }), current: customCurrent, bounds },
  {
    name: "physical pixels",
    args: args({ width: 16_384, height: 16_384, deviceScaleFactor: 1 }),
    current: customCurrent,
    bounds,
  },
  { name: "scale too large", args: args({ deviceScaleFactor: 5 }), current: customCurrent, bounds },
  {
    name: "fill with zero bounds",
    args: args({ preset: "fill" }),
    current: customCurrent,
    bounds: { x: 0, y: 0, width: 0, height: 0 },
  },
];

const cases = environmentCases.map(({ name, args: call, current, bounds: view }) => ({
  name,
  run: () =>
    snapshotReply("snapshotEnvironment", "resolveEnvironment", {
      args: call,
      environment: current,
      bounds: view,
      browserDimension: INPUT_LIMITS.browserDimension,
    }),
}));

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-environment-native-e2e");
mkdirSync(outDir, { recursive: true });

function matches(actual: unknown, expected: unknown): boolean {
  try {
    deepStrictEqual(actual, expected);
    return true;
  } catch {
    return false;
  }
}

const results = cases.map(({ name, run }) => ({ name, pass: matches(run() ?? null, EXPECTED[name]) }));
const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, cases: results };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} browser-environment-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
