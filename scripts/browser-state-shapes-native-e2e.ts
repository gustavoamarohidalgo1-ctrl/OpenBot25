import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { snapshotReply } from "../src/backend/browser-snapshot-native";
import {
  agentBrowserSessionKey,
  type BrowserTabSession,
  browserTabPartition,
  defaultBrowserEnvironment,
  readBrowserState,
  type StoredBrowserTab,
  storedSessionFields,
} from "../src/backend/browser-state";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "partition-agent": "openbot-browser-agent-k1",
  "partition-profile": "openbot-browser-profile-p1",
  "session-key": "91b175c653e709215353389251066b93",
  "session-key-empty": "e3b0c44298fc1c149afbf4c8996fb924",
  "default-environment": {
    viewport: {
      mode: "fill",
      width: 1200,
      height: 800,
      deviceScaleFactor: 1,
      preset: null
    },
    colorScheme: "system",
    reducedMotion: false
  },
  "tab-session-0": [
    {
      kind: "profile",
      profileId: "p1"
    }
  ],
  "tab-session-1": [
    {
      kind: "agent",
      key: "k1"
    }
  ],
  "tab-session-2": [
    null
  ],
  "tab-session-3": [
    {
      kind: "profile",
      profileId: "p2"
    }
  ],
  "session-fields-0": {},
  "session-fields-1": {
    agentSession: "k1"
  },
  "session-fields-2": {
    agentSession: "74420cd0a91ecf89d63e56105003f5dd",
    profile: "p1"
  },
  "environment-0": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-1": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-2": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-3": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-4": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-5": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-6": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-7": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-8": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-9": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "environment-10": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "shared-threads-0": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
        sharedThreadIds: [
          "a",
          "b"
        ],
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
      }
    ]
  },
  "shared-threads-1": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "shared-threads-2": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
        sharedThreadIds: [
          "x",
          "y"
        ],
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
      }
    ]
  },
  "shared-threads-3": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
        sharedThreadIds: [
          "t0",
          "t1",
          "t2",
          "t3",
          "t4",
          "t5",
          "t6",
          "t7",
          "t8",
          "t9",
          "t10",
          "t11",
          "t12",
          "t13",
          "t14",
          "t15",
          "t16",
          "t17",
          "t18",
          "t19",
          "t20",
          "t21",
          "t22",
          "t23",
          "t24",
          "t25",
          "t26",
          "t27",
          "t28",
          "t29",
          "t30",
          "t31",
          "t32",
          "t33",
          "t34",
          "t35",
          "t36",
          "t37",
          "t38",
          "t39",
          "t40",
          "t41",
          "t42",
          "t43",
          "t44",
          "t45",
          "t46",
          "t47",
          "t48",
          "t49",
          "t50",
          "t51",
          "t52",
          "t53",
          "t54",
          "t55",
          "t56",
          "t57",
          "t58",
          "t59",
          "t60",
          "t61",
          "t62",
          "t63"
        ],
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
      }
    ]
  },
  "shared-threads-4": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
        sharedThreadIds: [
          "ok"
        ],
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
      }
    ]
  },
  "shared-threads-5": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "stored-tab-0": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "stored-tab-1": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: "thread-1",
        ownerAgentId: "agent-x",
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
      }
    ]
  },
  "stored-tab-2": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "stored-tab-3": {
    version: 2,
    activeTabId: "t1",
    tabs: []
  },
  "stored-tab-4": {
    version: 2,
    activeTabId: "t1",
    tabs: []
  },
  "stored-tab-5": {
    version: 2,
    activeTabId: "t1",
    tabs: []
  },
  "stored-tab-6": {
    version: 2,
    activeTabId: "t1",
    tabs: []
  },
  "stored-tab-7": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: "th",
        ownerAgentId: "ag",
        agentSession: "0123456789abcdef0123456789abcdef",
        profile: "fedcba9876543210fedcba9876543210",
        sharedThreadIds: [
          "s1",
          "s2"
        ],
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
      }
    ]
  },
  "stored-tab-8": {
    version: 2,
    activeTabId: "t1",
    tabs: []
  },
  "stored-tab-9": {
    version: 2,
    activeTabId: "t1",
    tabs: []
  },
  "stored-tab-10": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "stored-tab-11": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "state-from-file-0": {
    version: 2,
    activeTabId: "t1",
    tabs: [
      {
        id: "t1",
        url: "https://example.com/a",
        ownerThreadId: null,
        ownerAgentId: "ag",
        environment: {
          viewport: {
            mode: "custom",
            width: 900,
            height: 700,
            deviceScaleFactor: 2,
            preset: "desktop"
          },
          colorScheme: "dark",
          reducedMotion: true
        }
      },
      {
        id: "t2",
        url: "https://x.com/",
        ownerThreadId: "th",
        ownerAgentId: null,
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
      }
    ]
  },
  "state-from-file-1": {
    version: 2,
    activeTabId: null,
    tabs: [
      {
        id: "t1",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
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
      }
    ]
  },
  "state-from-file-2": {
    version: 2,
    activeTabId: null,
    tabs: []
  },
  "state-from-file-3": {
    version: 2,
    activeTabId: null,
    tabs: [
      {
        id: "ok",
        url: "https://example.com/",
        ownerThreadId: null,
        ownerAgentId: null,
        sharedThreadIds: [
          "s"
        ],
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
      }
    ]
  },
  "state-from-file-4": {
    version: 2,
    activeTabId: null,
    tabs: []
  },
  "reown-0": [
    {
      id: "t1",
      url: "https://example.com",
      ownerAgentId: "agent-123e4567-e89b-42d3-a456-426614174000",
      ownerThreadId: "thread-new"
    }
  ],
  "reown-1": [
    {
      id: "t1",
      url: "https://example.com",
      ownerAgentId: null,
      ownerThreadId: "thread-1"
    }
  ],
  "reown-2": [
    {
      id: "t1",
      url: "https://example.com",
      ownerAgentId: "agent-123e4567-e89b-42d3-a456-426614174000",
      ownerThreadId: null
    }
  ],
  "reown-3": [
    {
      id: "t1",
      url: "https://example.com",
      ownerAgentId: "agent-123e4567-e89b-42d3-a456-426614174000",
      ownerThreadId: "thread-from-agent-123e4567-e89b-42d3-a456-426614174000"
    }
  ],
  "reown-4": [
    {
      id: "t1",
      url: "https://example.com",
      ownerAgentId: "missing",
      ownerThreadId: "thread-missing"
    }
  ],
  "reown-5": [
    {
      id: "t1",
      url: "https://example.com",
      ownerAgentId: null,
      ownerThreadId: null
    }
  ],
  "resolve-env-0": {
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
  "resolve-env-1": {
    environment: {
      viewport: {
        mode: "fill",
        width: 1000,
        height: 700,
        deviceScaleFactor: 1,
        preset: null
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "resolve-env-2": {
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
  "resolve-env-3": {
    environment: {
      viewport: {
        mode: "custom",
        width: 820,
        height: 1180,
        deviceScaleFactor: 1,
        preset: "tablet"
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "resolve-env-4": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1000,
        height: 700,
        deviceScaleFactor: 2,
        preset: null
      },
      colorScheme: "system",
      reducedMotion: false
    }
  },
  "resolve-env-5": {
    environment: {
      viewport: {
        mode: "custom",
        width: 800,
        height: 700,
        deviceScaleFactor: 2,
        preset: "mobile"
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "resolve-env-6": {
    error: "Viewport dimensions are outside the supported range."
  },
  "resolve-env-7": {
    error: "Viewport dimensions are outside the supported range."
  },
  "resolve-env-8": {
    error: "deviceScaleFactor must be between 0.5 and 4."
  },
  "resolve-env-9": {
    error: "deviceScaleFactor must be between 0.5 and 4."
  },
  "resolve-env-10": {
    error: "The physical viewport must not exceed 8,388,608 pixels."
  },
  "resolve-env-11": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1200,
        height: 800,
        deviceScaleFactor: 1,
        preset: null
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "resolve-env-12": {
    environment: {
      viewport: {
        mode: "custom",
        width: 1000,
        height: 700,
        deviceScaleFactor: 2,
        preset: null
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "resolve-env-13": {
    environment: {
      viewport: {
        mode: "custom",
        width: 801,
        height: 600,
        deviceScaleFactor: 2,
        preset: "mobile"
      },
      colorScheme: "dark",
      reducedMotion: true
    }
  },
  "resolve-env-14": {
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
  }
};

const stateDir = join(import.meta.dir, "..", ".openbot-build", "browser-state-shapes-native-e2e", "states");
mkdirSync(stateDir, { recursive: true });
async function savedState(name: string, file: DynamicRecord, version: 1 | 2) {
  const path = join(stateDir, `${name}.json`);
  writeFileSync(path, JSON.stringify({ ...file, version }));
  const { state } = await Effect.runPromise(readBrowserState(path));
  return state;
}

const tabSessionCases: Array<{ readonly agentSession?: string; readonly profile?: string }> = [
  { profile: "p1", agentSession: "k1" },
  { agentSession: "k1" },
  {},
  { profile: "p2" },
];
const fieldCases: Array<BrowserTabSession | undefined> = [
  undefined,
  { kind: "agent", key: "k1" },
  { kind: "profile", profileId: "p1" },
];
const environmentCases: unknown[] = [
  {
    viewport: { mode: "fill", width: 1200, height: 800, deviceScaleFactor: 1, preset: null },
    colorScheme: "system",
    reducedMotion: false,
  },
  {
    viewport: { mode: "custom", width: 100, height: 800, deviceScaleFactor: 1, preset: "desktop" },
    colorScheme: "dark",
    reducedMotion: true,
  },
  {
    viewport: { mode: "custom", width: 800, height: 600, deviceScaleFactor: 5, preset: null },
    colorScheme: "light",
    reducedMotion: false,
  },
  {
    viewport: { mode: "custom", width: 16384, height: 16384, deviceScaleFactor: 4, preset: "mobile" },
    colorScheme: "light",
    reducedMotion: false,
  },
  {
    viewport: { mode: "other", width: 800, height: 600, deviceScaleFactor: 1, preset: null },
    colorScheme: "light",
    reducedMotion: false,
  },
  {
    viewport: { mode: "fill", width: 800, height: 600, deviceScaleFactor: 1, preset: "bad" },
    colorScheme: "light",
    reducedMotion: false,
  },
  {
    viewport: { mode: "fill", width: 800, height: 600, deviceScaleFactor: 1, preset: null },
    colorScheme: "sepia",
    reducedMotion: false,
  },
  {
    viewport: { mode: "fill", width: 800, height: 600, deviceScaleFactor: 1, preset: null },
    colorScheme: "light",
    reducedMotion: "yes",
  },
  null,
  "nope",
  {
    viewport: { mode: "fill", width: "800", height: 600, deviceScaleFactor: 1, preset: null },
    colorScheme: "light",
    reducedMotion: false,
  },
];
const sharedCases: unknown[] = [
  ["a", "b", "a", ""],
  "nope",
  [1, "x", null, "y"],
  Array.from({ length: 70 }, (_, index) => `t${index}`),
  ["x".repeat(129), "ok"],
  [],
];

const GENERATED = "123e4567-e89b-42d3-a456-426614174000";
const SESSION_KEY = "0123456789abcdef0123456789abcdef";
const PROFILE_ID = "fedcba9876543210fedcba9876543210";

const storedTabCases: unknown[] = [
  { id: "t1", url: "https://example.com", ownerThreadId: null, ownerAgentId: null },
  { id: "t1", url: "https://example.com", ownerThreadId: "thread-1", ownerBotId: "agent-x" },
  { id: "t1", url: "https://example.com", ownerThreadId: null, ownerAgentId: null, ownerBotId: "agent-y" },
  { id: "x".repeat(129), url: "https://example.com", ownerThreadId: null, ownerAgentId: null },
  { id: "t1", url: "ftp://example.com", ownerThreadId: null, ownerAgentId: null },
  { id: "t1", url: "https://example.com", ownerAgentId: null },
  { id: "t1", url: "https://example.com", ownerThreadId: 9, ownerAgentId: null },
  {
    id: "t1",
    url: "https://example.com",
    ownerThreadId: "th",
    ownerAgentId: "ag",
    agentSession: SESSION_KEY,
    profile: PROFILE_ID,
    sharedThreadIds: ["s1", "s1", "s2"],
  },
  { id: "t1", url: "https://example.com", ownerThreadId: null, ownerAgentId: null, agentSession: "XYZ" },
  { id: "t1", url: "https://example.com", ownerThreadId: null, ownerAgentId: null, profile: "bad" },
  {
    id: "t1",
    url: "https://example.com",
    ownerThreadId: null,
    ownerAgentId: null,
    environment: {
      viewport: { mode: "fill", width: 1200, height: 800, deviceScaleFactor: 1, preset: null },
      colorScheme: "system",
      reducedMotion: false,
    },
  },
  { id: "t1", url: "https://example.com", ownerThreadId: null, ownerAgentId: null, environment: { bad: true } },
];
function reownTab(ownerAgentId: string | null, ownerThreadId: string | null): StoredBrowserTab {
  return { id: "t1", url: "https://example.com", ownerAgentId, ownerThreadId };
}

const reownCases: Array<{
  readonly tab: StoredBrowserTab;
  readonly agents: Array<{ id: string; threadId: string | null }>;
}> = [
  {
    tab: reownTab(`agent-${GENERATED}`, "thread-old"),
    agents: [{ id: `agent-${GENERATED}`, threadId: "thread-new" }],
  },
  {
    tab: reownTab(null, "thread-1"),
    agents: [
      { id: "someone", threadId: "thread-2" },
      { id: "other", threadId: "thread-1" },
    ],
  },
  {
    tab: reownTab(`bot-${GENERATED}`, null),
    agents: [{ id: `agent-${GENERATED}`, threadId: "thread-9" }],
  },
  {
    tab: reownTab("someone-else", `thread-from-bot-${GENERATED}`),
    agents: [{ id: `agent-${GENERATED}`, threadId: `thread-from-agent-${GENERATED}` }],
  },
  {
    tab: reownTab("missing", "thread-missing"),
    agents: [{ id: "someone", threadId: "thread-1" }],
  },
  { tab: reownTab(null, null), agents: [{ id: "someone", threadId: "thread-1" }] },
];

const validEnv = {
  viewport: { mode: "custom", width: 900, height: 700, deviceScaleFactor: 2, preset: "desktop" },
  colorScheme: "dark",
  reducedMotion: true,
};

const stateCases: Array<{ readonly file: DynamicRecord; readonly version: 1 | 2 }> = [
  {
    file: {
      activeTabId: "t1",
      tabs: [
        { id: "t1", url: "https://example.com/a", ownerThreadId: null, ownerAgentId: "ag", environment: validEnv },
        { id: "t1", url: "https://example.com/dup", ownerThreadId: null, ownerAgentId: null },
        { id: "t2", url: "https://x.com/i/jf/onboarding/web?x=1", ownerThreadId: "th", ownerAgentId: null },
      ],
    },
    version: 2,
  },
  {
    file: {
      activeTabId: 42,
      tabs: [{ id: "t1", url: "https://example.com", ownerThreadId: null, ownerAgentId: null, environment: validEnv }],
    },
    version: 1,
  },
  { file: { tabs: "nope" }, version: 2 },
  {
    file: {
      tabs: [
        { id: "bad", url: "ftp://example.com", ownerThreadId: null, ownerAgentId: null },
        { id: "ok", url: "https://example.com", ownerThreadId: null, ownerAgentId: null, sharedThreadIds: ["s"] },
      ],
    },
    version: 2,
  },
  { file: {}, version: 1 },
];
const environment = {
  viewport: { mode: "fill", width: 1200, height: 800, deviceScaleFactor: 1, preset: null },
  colorScheme: "system",
  reducedMotion: false,
};
const customEnvironment = {
  viewport: { mode: "custom", width: 900, height: 700, deviceScaleFactor: 2, preset: "mobile" },
  colorScheme: "dark",
  reducedMotion: true,
};
const resolveCases = [
  { value: { tabId: "tab-1" }, current: environment },
  { value: { tabId: "tab-1", preset: "fill" }, current: customEnvironment },
  { value: { tabId: "tab-1", preset: "desktop" }, current: environment },
  { value: { tabId: "tab-1", preset: "tablet", deviceScaleFactor: 1 }, current: environment },
  { value: { tabId: "tab-1", deviceScaleFactor: 2 }, current: environment },
  { value: { tabId: "tab-1", width: 800 }, current: customEnvironment },
  { value: { tabId: "tab-1", width: 100 }, current: customEnvironment },
  { value: { tabId: "tab-1", width: 20000 }, current: environment },
  { value: { tabId: "tab-1", deviceScaleFactor: 5 }, current: customEnvironment },
  { value: { tabId: "tab-1", deviceScaleFactor: 0.4 }, current: customEnvironment },
  { value: { tabId: "tab-1", width: 4000, height: 3000, deviceScaleFactor: 2 }, current: environment },
  { value: { tabId: "tab-1", preset: "custom", colorScheme: "dark", reducedMotion: true }, current: environment },
  { value: { tabId: "tab-1", preset: "fill", deviceScaleFactor: 2 }, current: customEnvironment },
  { value: { tabId: "tab-1", width: 800.6, height: 600.4 }, current: customEnvironment },
  { value: { tabId: "tab-1", preset: "mobile" }, current: environment },
];
const ownedTab = { id: "t1", url: "https://example.com", ownerThreadId: null, ownerAgentId: null };
const savedCases = [
  ...environmentCases.map((value, index) => ({
    name: `environment-${index}`,
    file: { activeTabId: "t1", tabs: [{ ...ownedTab, environment: value }] },
    version: 2 as const,
  })),
  ...sharedCases.map((value, index) => ({
    name: `shared-threads-${index}`,
    file: { activeTabId: "t1", tabs: [{ ...ownedTab, sharedThreadIds: value }] },
    version: 2 as const,
  })),
  ...storedTabCases.map((value, index) => ({
    name: `stored-tab-${index}`,
    file: { activeTabId: "t1", tabs: [value] },
    version: 2 as const,
  })),
  ...stateCases.map(({ file, version }, index) => ({ name: `state-from-file-${index}`, file, version })),
];
const savedStates = new Map<string, unknown>();
for (const { name, file, version } of savedCases) savedStates.set(name, await savedState(name, file, version));

const cases = [
  { name: "partition-agent", run: (): unknown => browserTabPartition({ kind: "agent", key: "k1" }) },
  { name: "partition-profile", run: () => browserTabPartition({ kind: "profile", profileId: "p1" }) },
  { name: "session-key", run: () => agentBrowserSessionKey("agent-42") },
  { name: "session-key-empty", run: () => agentBrowserSessionKey("") },
  { name: "default-environment", run: () => defaultBrowserEnvironment() },
  ...tabSessionCases.map((tab, index) => ({
    name: `tab-session-${index}`,
    run: () => snapshotReply("snapshotTabSessions", "tabSessions", { items: [tab] }),
  })),
  ...fieldCases.map((session, index) => ({ name: `session-fields-${index}`, run: () => storedSessionFields(session) })),
  ...savedCases.map(({ name }) => ({ name, run: () => savedStates.get(name) })),
  ...reownCases.map(({ tab, agents }, index) => ({
    name: `reown-${index}`,
    run: () => snapshotReply("snapshotReownedTabs", "reownStoredTabs", { items: [tab], agents }),
  })),
  ...resolveCases.map(({ value, current }, index) => ({
    name: `resolve-env-${index}`,
    run: () =>
      snapshotReply("snapshotEnvironment", "resolveEnvironment", {
        args: value,
        environment: current,
        bounds: { x: 0, y: 0, width: 1000, height: 700 },
        browserDimension: INPUT_LIMITS.browserDimension,
      }),
  })),
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-state-shapes-native-e2e");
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
  throw new Error(`${report.failed} browser-state-shapes-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
