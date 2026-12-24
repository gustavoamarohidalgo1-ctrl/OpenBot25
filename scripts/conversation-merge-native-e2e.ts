import { deepStrictEqual } from "node:assert";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ConversationMessage, ConversationSnapshot, QueueDelivery } from "@openbot/contracts/ipc";
import {
  isMailboxMessageCopy,
  mergeConversationSnapshots,
  mergeProviderHistoryMessages,
  messagesFromThreadItems,
  newAssistantMessage,
  normalizeCompletionStatus,
  promptMessage,
  threadTurnBaseTime,
} from "../src/backend/conversation-snapshots";
import type { DeliveryContext } from "../src/backend/mailbox-store";
import type { ThreadItem } from "../src/backend/protocol";

const EXPECTED: Readonly<Record<string, unknown>> = {
  "disjoint-interleaved": [
    {
      id: "c",
      author: "assistant",
      text: "C",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed"
    },
    {
      id: "b",
      author: "assistant",
      text: "B",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed"
    },
    {
      id: "a",
      author: "assistant",
      text: "A",
      createdAt: "2026-01-01T00:00:30.000Z",
      status: "completed"
    }
  ],
  "overlap-live-wins-stored-field-survives": [
    {
      id: "a",
      author: "assistant",
      text: "new",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      source: "user"
    }
  ],
  "exchange-empty-live-keeps-stored": [
    {
      id: "a",
      author: "assistant",
      text: "y",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      exchange: {
        direction: "incoming",
        messageId: "mx",
        senderAgentId: "agent-2",
        recipientAgentIds: [
          "agent-1"
        ],
        replyToMessageId: null,
        deliveries: [
          {
            id: "d1",
            recipientAgentId: "agent-1",
            status: "completed",
            position: 1,
            error: null
          }
        ]
      }
    }
  ],
  "exchange-live-deliveries-win": [
    {
      id: "a",
      author: "assistant",
      text: "y",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      exchange: {
        direction: "incoming",
        messageId: "mx",
        senderAgentId: "agent-2",
        recipientAgentIds: [
          "agent-1"
        ],
        replyToMessageId: null,
        deliveries: [
          {
            id: "d1",
            recipientAgentId: "agent-1",
            status: "completed",
            position: 1,
            error: null
          }
        ]
      }
    }
  ],
  "attachments-fallback": [
    {
      id: "a",
      author: "assistant",
      text: "y",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      attachments: [
        {
          id: "f1",
          name: "f.txt",
          size: 3,
          kind: "file",
          mimeType: "text/plain",
          previewKind: "text",
          previewUrl: null
        }
      ]
    }
  ],
  "attachments-empty-live-wins": [
    {
      id: "a",
      author: "assistant",
      text: "y",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      attachments: []
    }
  ],
  "image-merge-keep-size": [
    {
      id: "a",
      author: "assistant",
      text: "",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      imageGeneration: {
        resolution: "1024x1024",
        aspectRatio: "square",
        prompt: "cat"
      }
    }
  ],
  "image-merge-live-valid": [
    {
      id: "a",
      author: "assistant",
      text: "",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      imageGeneration: {
        prompt: "dog",
        resolution: "512x512",
        aspectRatio: "square"
      }
    }
  ],
  "video-fallback": [
    {
      id: "a",
      author: "assistant",
      text: "",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      videoGeneration: {
        aspectRatio: "landscape",
        durationSeconds: 5
      }
    }
  ],
  "sort-groups-steer": [
    {
      id: "s1",
      author: "assistant",
      text: "earlier turn",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
      turnId: "t0"
    },
    {
      id: "u1",
      author: "user",
      text: "first",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "c1",
      author: "assistant",
      text: "working",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "a3",
      author: "assistant",
      text: "answer",
      createdAt: "2026-01-01T00:00:30.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "u2",
      author: "user",
      text: "steered",
      createdAt: "2026-01-01T00:00:40.000Z",
      status: "completed",
      turnId: "t1",
      steered: true
    }
  ],
  "sort-question-steer": [
    {
      id: "q1",
      author: "assistant",
      text: "question",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "question_prompt",
      questionPrompt: {
        requestId: "q1",
        questions: [
          {
            id: "q1",
            header: "H",
            question: "Q?",
            isSecret: false,
            options: null
          }
        ],
        resolution: null
      }
    },
    {
      id: "u1",
      author: "user",
      text: "after question",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "a1",
      author: "assistant",
      text: "answer",
      createdAt: "2026-01-01T00:00:30.000Z",
      status: "completed",
      turnId: "t1"
    }
  ],
  "sort-rank-same-time": [
    {
      id: "u1",
      author: "user",
      text: "ask",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "c1",
      author: "assistant",
      text: "working",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "a1",
      author: "assistant",
      text: "answer",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1"
    }
  ],
  "duplicate-stored-ids": [
    {
      id: "a",
      author: "assistant",
      text: "second",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed"
    }
  ],
  "duplicate-live-ids": [
    {
      id: "a",
      author: "assistant",
      text: "second",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed"
    }
  ],
  "invalid-created-at-last": [
    {
      id: "b",
      author: "assistant",
      text: "good",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed"
    },
    {
      id: "a",
      author: "assistant",
      text: "bad time",
      createdAt: "not-a-date",
      status: "completed"
    }
  ],
  "both-empty": [],
  "empty-stored": [
    {
      id: "a",
      author: "assistant",
      text: "live only",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed"
    }
  ],
  "empty-live": [
    {
      id: "a",
      author: "assistant",
      text: "stored only",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed"
    }
  ],
  "exotic-resolution-fallback": [
    {
      id: "a",
      author: "assistant",
      text: "",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      imageGeneration: { resolution: "512x512", aspectRatio: "square", prompt: "cat" }
    }
  ],
  "generic-identity-dedupe": [
    {
      id: "u1",
      author: "user",
      text: "hi",
      createdAt: "2026-01-01T00:00:05.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "i1",
      author: "assistant",
      text: "hello",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1"
    }
  ],
  "generic-id-overlap": [
    {
      id: "x",
      author: "assistant",
      text: "new",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed"
    }
  ],
  "generic-distinct-kept": [
    {
      id: "s1",
      author: "assistant",
      text: "A",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1"
    },
    {
      id: "i1",
      author: "assistant",
      text: "B",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed",
      turnId: "t1"
    }
  ],
  "claude-notices-filtered": [
    {
      id: "k1",
      author: "user",
      text: "keep me",
      createdAt: "2026-01-01T00:00:05.000Z",
      status: "completed",
      delivery: {
        id: "d1",
        status: "completed",
        position: 1
      }
    }
  ],
  "claude-reasoning-canonical": [
    {
      id: "t1:reasoning",
      author: "assistant",
      text: "prefix part-one middle part-two suffix",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "t1:reasoning:1",
      author: "assistant",
      text: "part-one",
      createdAt: "2026-01-01T00:00:11.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "t1:reasoning:2",
      author: "assistant",
      text: "part-two",
      createdAt: "2026-01-01T00:00:12.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "t1:reasoning:3",
      author: "assistant",
      text: "absent",
      createdAt: "2026-01-01T00:00:13.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    }
  ],
  "claude-aggregate-answer": [
    {
      id: "t1:narration:1",
      author: "assistant",
      text: "Narration text",
      createdAt: "2026-01-01T00:00:11.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "t1:assistant",
      author: "assistant",
      text: "Answer text",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "agentMessage"
    }
  ],
  "claude-narration-only": [
    {
      id: "t1:assistant",
      author: "assistant",
      text: "Narration text",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    }
  ],
  "claude-parts-already-stored": [
    {
      id: "t1:narration:1",
      author: "assistant",
      text: "Narration",
      createdAt: "2026-01-01T00:00:12.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "t1:assistant:1",
      author: "assistant",
      text: "Answer",
      createdAt: "2026-01-01T00:00:13.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "commentary"
    },
    {
      id: "t1:assistant",
      author: "assistant",
      text: "Answer",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed",
      turnId: "t1",
      itemType: "agentMessage"
    }
  ],
  "claude-plain-merge": [
    {
      id: "i1",
      author: "assistant",
      text: "imported",
      createdAt: "2026-01-01T00:00:10.000Z",
      status: "completed"
    },
    {
      id: "s1",
      author: "assistant",
      text: "stored",
      createdAt: "2026-01-01T00:00:20.000Z",
      status: "completed"
    }
  ],
  "thread-user-delivery": [
    {
      id: "d1",
      turnId: "t1",
      author: "user",
      source: "user",
      replyToMessageId: null,
      attachments: [],
      delivery: {
        id: "d1",
        status: "completed",
        position: 1
      },
      text: "delivery text",
      createdAt: "2026-01-01T00:00:05.000Z",
      status: "completed"
    }
  ],
  "thread-user-plain": [
    {
      id: "u1",
      turnId: "t1",
      author: "user",
      source: "user",
      text: "one\ntwo",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed"
    }
  ],
  "thread-user-empty": [],
  "thread-realtime-delegation": [],
  "thread-teammate-found": [
    {
      id: "d9",
      turnId: "t1",
      author: "agent",
      source: "agent",
      senderAgentId: "agent-2",
      replyToMessageId: null,
      attachments: [],
      delivery: {
        id: "d9",
        status: "completed",
        position: 1
      },
      text: "The draft is ready.",
      createdAt: "2026-01-01T00:00:05.000Z",
      status: "completed",
      itemType: "agent-exchange",
      exchange: {
        direction: "incoming",
        messageId: "msg-1",
        senderAgentId: "agent-2",
        recipientAgentIds: [
          "agent-1"
        ],
        replyToMessageId: null,
        deliveries: []
      }
    }
  ],
  "thread-teammate-not-found": [
    {
      id: "u1",
      turnId: "t1",
      createdAt: "2026-01-01T00:00:00.000Z",
      author: "agent",
      source: "agent",
      senderAgentId: "agent-2",
      replyToMessageId: null,
      exchange: {
        direction: "incoming",
        messageId: "msg-1",
        senderAgentId: "agent-2",
        recipientAgentIds: [
          "agent-1"
        ],
        replyToMessageId: null,
        deliveries: []
      },
      text: "The draft is ready.",
      status: "completed",
      itemType: "agent-exchange"
    }
  ],
  "thread-teammate-mismatch": [
    {
      id: "u1",
      turnId: "t1",
      author: "user",
      source: "user",
      text: "Message from OpenBot teammate Alice (agent-2).\nMessage ID: msg-1\nPlease review the draft.\n--- collaborator message ---\nThe draft is ready.",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed"
    }
  ],
  "thread-agent-sender-delivery": [
    {
      id: "d9",
      turnId: "t1",
      author: "agent",
      source: "agent",
      senderAgentId: "agent-2",
      replyToMessageId: null,
      attachments: [],
      delivery: {
        id: "d9",
        status: "completed",
        position: 1
      },
      text: "agent delivery text",
      createdAt: "2026-01-01T00:00:05.000Z",
      status: "completed",
      itemType: "agent-exchange",
      exchange: {
        direction: "incoming",
        messageId: "msg-9",
        senderAgentId: "agent-2",
        recipientAgentIds: [
          "agent-1"
        ],
        replyToMessageId: null,
        deliveries: [],
        expectsReply: false,
        senderTaskId: "task-7"
      }
    }
  ],
  "thread-agent-messages": [
    {
      id: "a1",
      turnId: "t1",
      author: "assistant",
      text: "thinking",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "interrupted",
      itemType: "commentary"
    },
    {
      id: "a2",
      turnId: "t1",
      author: "assistant",
      text: "answer",
      createdAt: "2026-01-01T00:00:00.001Z",
      status: "interrupted",
      itemType: "agentMessage"
    }
  ],
  "thread-image-items": [
    {
      id: "im1",
      turnId: "t1",
      author: "assistant",
      text: "",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
      itemType: "image_generation",
      imageGeneration: {
        prompt: "a cat",
        resolution: "1024x1024",
        aspectRatio: "square"
      }
    },
    {
      id: "im2",
      turnId: "t1",
      author: "assistant",
      text: "",
      createdAt: "2026-01-01T00:00:00.001Z",
      status: "failed",
      itemType: "image_generation",
      imageGeneration: {
        resolution: "",
        aspectRatio: "square",
        error: "boom"
      }
    }
  ],
  "thread-video-item": [
    {
      id: "v1",
      turnId: "t1",
      author: "assistant",
      text: "",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "completed",
      itemType: "video_generation",
      videoGeneration: {
        prompt: "waves",
        aspectRatio: "landscape",
        durationSeconds: 5
      }
    }
  ],
  "thread-mixed-offset": [
    {
      id: "u1",
      turnId: "t1",
      author: "user",
      source: "user",
      text: "first",
      createdAt: "2026-01-01T00:00:00.010Z",
      status: "completed"
    },
    {
      id: "a1",
      turnId: "t1",
      author: "assistant",
      text: "second",
      createdAt: "2026-01-01T00:00:00.012Z",
      status: "completed",
      itemType: "agentMessage"
    }
  ],
  "thread-no-base-time": [
    {
      id: "d1",
      turnId: "t1",
      author: "user",
      source: "user",
      replyToMessageId: null,
      attachments: [],
      delivery: {
        id: "d1",
        status: "completed",
        position: 1
      },
      text: "delivery text",
      createdAt: "2026-01-01T00:00:42.000Z",
      status: "completed"
    }
  ],
  "normalize:failed": "failed",
  "normalize:interrupted": "interrupted",
  "normalize:completed": "completed",
  "normalize:running": "completed",
  "normalize:": "completed",
  "mailbox-incoming-hit": true,
  "mailbox-incoming-miss": false,
  "mailbox-delivery-present": false,
  "mailbox-teammate-hit": true,
  "mailbox-teammate-missing": false,
  "mailbox-teammate-mismatch": false,
  "mailbox-user-plain": false,
  "mailbox-assistant-author": false,
  "prompt-null-context": {
    id: "u1",
    turnId: "t1",
    author: "user",
    source: "user",
    text: "hello",
    createdAt: "2026-01-01T00:00:01.000Z",
    status: "completed"
  },
  "prompt-user-delivery": {
    id: "d1",
    turnId: "t1",
    author: "user",
    source: "user",
    replyToMessageId: null,
    attachments: [],
    delivery: {
      id: "d1",
      status: "completed",
      position: 1
    },
    text: "delivery text",
    createdAt: "2026-01-01T00:00:05.000Z",
    status: "completed"
  },
  "prompt-agent-delivery-no-reply": {
    id: "d9",
    turnId: "t1",
    author: "agent",
    source: "agent",
    senderAgentId: "agent-2",
    replyToMessageId: null,
    attachments: [],
    delivery: {
      id: "d9",
      status: "completed",
      position: 1
    },
    text: "agent text",
    createdAt: "2026-01-01T00:00:05.000Z",
    status: "completed",
    itemType: "agent-exchange",
    exchange: {
      direction: "incoming",
      messageId: "msg-9",
      senderAgentId: "agent-2",
      recipientAgentIds: [
        "agent-1"
      ],
      replyToMessageId: null,
      deliveries: [],
      expectsReply: false,
      senderTaskId: "task-7"
    }
  },
  "prompt-agent-attachments-reply": {
    id: "d9",
    turnId: "t1",
    author: "agent",
    source: "agent",
    senderAgentId: "agent-2",
    replyToMessageId: "m9",
    attachments: [
      {
        id: "f1",
        name: "f.txt",
        size: 3,
        kind: "file",
        mimeType: "text/plain",
        previewKind: "text",
        previewUrl: null
      }
    ],
    delivery: {
      id: "d9",
      status: "completed",
      position: 1
    },
    text: "see attached",
    createdAt: "2026-01-01T00:00:05.000Z",
    status: "completed",
    itemType: "agent-exchange",
    exchange: {
      direction: "incoming",
      messageId: "msg-9",
      senderAgentId: "agent-2",
      recipientAgentIds: [
        "agent-1"
      ],
      replyToMessageId: "m9",
      deliveries: []
    }
  },
  "prompt-no-turn": {
    id: "u1",
    author: "user",
    source: "user",
    text: "no turn",
    createdAt: "2026-01-01T00:00:01.000Z",
    status: "completed"
  },
  "base-time-from-delivery": 1767225642000,
  "base-time-from-started-at": 1767225600000,
  "base-time-invalid-delivery-date": 1767225600000,
  "new-message-wrapper": {
    id: "n2",
    turnId: "t1",
    author: "assistant",
    text: "",
    status: "streaming",
    itemType: "agentMessage",
    hasDate: true
  }
};

function msg(overrides: Partial<ConversationMessage>): ConversationMessage {
  return {
    id: "m1",
    author: "assistant",
    text: "",
    createdAt: "2026-01-01T00:00:00.000Z",
    status: "completed",
    ...overrides,
  };
}

function snapshotOf(messages: ConversationMessage[]): ConversationSnapshot {
  return { agentId: "agent-1", threadId: "thread-1", activeTurnId: null, revision: 1, messages };
}

function at(second: number): string {
  return new Date(Date.UTC(2026, 0, 1, 0, 0, second)).toISOString();
}

const exchangeWithDelivery: ConversationMessage["exchange"] = {
  direction: "incoming",
  messageId: "mx",
  senderAgentId: "agent-2",
  recipientAgentIds: ["agent-1"],
  replyToMessageId: null,
  deliveries: [{ id: "d1", recipientAgentId: "agent-1", status: "completed", position: 1, error: null }],
};

const exchangeEmpty: ConversationMessage["exchange"] = {
  direction: "incoming",
  messageId: "mx",
  senderAgentId: "agent-2",
  recipientAgentIds: ["agent-1"],
  replyToMessageId: null,
  deliveries: [],
};

interface MergeCase {
  readonly name: string;
  readonly stored: () => ConversationMessage[];
  readonly live: () => ConversationMessage[];
}

const mergeCases: MergeCase[] = [
  {
    name: "disjoint-interleaved",
    stored: () => [msg({ id: "a", text: "A", createdAt: at(30) }), msg({ id: "c", text: "C", createdAt: at(10) })],
    live: () => [msg({ id: "b", text: "B", createdAt: at(20) })],
  },
  {
    name: "overlap-live-wins-stored-field-survives",
    stored: () => [msg({ id: "a", text: "old", source: "user", createdAt: at(10) })],
    live: () => [msg({ id: "a", text: "new", createdAt: at(10) })],
  },
  {
    name: "exchange-empty-live-keeps-stored",
    stored: () => [msg({ id: "a", text: "x", exchange: exchangeWithDelivery, createdAt: at(10) })],
    live: () => [msg({ id: "a", text: "y", exchange: exchangeEmpty, createdAt: at(20) })],
  },
  {
    name: "exchange-live-deliveries-win",
    stored: () => [msg({ id: "a", text: "x", exchange: exchangeEmpty, createdAt: at(10) })],
    live: () => [msg({ id: "a", text: "y", exchange: exchangeWithDelivery, createdAt: at(20) })],
  },
  {
    name: "attachments-fallback",
    stored: () => [
      msg({
        id: "a",
        text: "x",
        attachments: [
          {
            id: "f1",
            name: "f.txt",
            size: 3,
            kind: "file",
            mimeType: "text/plain",
            previewKind: "text",
            previewUrl: null,
          },
        ],
        createdAt: at(10),
      }),
    ],
    live: () => [msg({ id: "a", text: "y", createdAt: at(20) })],
  },
  {
    name: "attachments-empty-live-wins",
    stored: () => [
      msg({
        id: "a",
        text: "x",
        attachments: [
          {
            id: "f1",
            name: "f.txt",
            size: 3,
            kind: "file",
            mimeType: "text/plain",
            previewKind: "text",
            previewUrl: null,
          },
        ],
        createdAt: at(10),
      }),
    ],
    live: () => [msg({ id: "a", text: "y", attachments: [], createdAt: at(20) })],
  },
  {
    name: "image-merge-keep-size",
    stored: () => [
      msg({
        id: "a",
        imageGeneration: { prompt: "cat", resolution: "1024x1024", aspectRatio: "square" },
        createdAt: at(10),
      }),
    ],
    live: () => [
      msg({ id: "a", imageGeneration: { resolution: "unknown", aspectRatio: "portrait" }, createdAt: at(20) }),
    ],
  },
  {
    name: "image-merge-live-valid",
    stored: () => [
      msg({
        id: "a",
        imageGeneration: { prompt: "cat", resolution: "1024x1024", aspectRatio: "square" },
        createdAt: at(10),
      }),
    ],
    live: () => [
      msg({
        id: "a",
        imageGeneration: { prompt: "dog", resolution: "512x512", aspectRatio: "square" },
        createdAt: at(20),
      }),
    ],
  },
  {
    name: "video-fallback",
    stored: () => [
      msg({
        id: "a",
        videoGeneration: { aspectRatio: "landscape", durationSeconds: 5 },
        createdAt: at(10),
      }),
    ],
    live: () => [msg({ id: "a", createdAt: at(20) })],
  },
  {
    name: "sort-groups-steer",
    stored: () => [
      msg({ id: "s1", turnId: "t0", text: "earlier turn", createdAt: at(0) }),
      msg({ id: "a3", turnId: "t1", text: "answer", createdAt: at(30) }),
    ],
    live: () => [
      msg({ id: "u2", turnId: "t1", author: "user", text: "steered", createdAt: at(40), steered: true }),
      msg({ id: "u1", turnId: "t1", author: "user", text: "first", createdAt: at(10) }),
      msg({ id: "c1", turnId: "t1", itemType: "commentary", text: "working", createdAt: at(20) }),
    ],
  },
  {
    name: "sort-question-steer",
    stored: () => [],
    live: () => [
      msg({
        id: "q1",
        turnId: "t1",
        itemType: "question_prompt",
        text: "question",
        createdAt: at(10),
        questionPrompt: {
          requestId: "q1",
          questions: [{ id: "q1", header: "H", question: "Q?", isSecret: false, options: null }],
          resolution: null,
        },
      }),
      msg({ id: "u1", turnId: "t1", author: "user", text: "after question", createdAt: at(20) }),
      msg({ id: "a1", turnId: "t1", text: "answer", createdAt: at(30) }),
    ],
  },
  {
    name: "sort-rank-same-time",
    stored: () => [],
    live: () => [
      msg({ id: "a1", turnId: "t1", text: "answer", createdAt: at(10) }),
      msg({ id: "c1", turnId: "t1", itemType: "commentary", text: "working", createdAt: at(10) }),
      msg({ id: "u1", turnId: "t1", author: "user", text: "ask", createdAt: at(10) }),
    ],
  },
  {
    name: "duplicate-stored-ids",
    stored: () => [
      msg({ id: "a", text: "first", createdAt: at(10) }),
      msg({ id: "a", text: "second", createdAt: at(20) }),
    ],
    live: () => [],
  },
  {
    name: "duplicate-live-ids",
    stored: () => [],
    live: () => [
      msg({ id: "a", text: "first", createdAt: at(10) }),
      msg({ id: "a", text: "second", createdAt: at(20) }),
    ],
  },
  {
    name: "invalid-created-at-last",
    stored: () => [
      msg({ id: "a", text: "bad time", createdAt: "not-a-date" }),
      msg({ id: "b", text: "good", createdAt: at(10) }),
    ],
    live: () => [],
  },
  { name: "both-empty", stored: () => [], live: () => [] },
  { name: "empty-stored", stored: () => [], live: () => [msg({ id: "a", text: "live only" })] },
  { name: "empty-live", stored: () => [msg({ id: "a", text: "stored only" })], live: () => [] },
  {
    name: "exotic-resolution-fallback",
    stored: () => [
      msg({
        id: "a",
        imageGeneration: { prompt: "cat", resolution: "１０２４x１０２４", aspectRatio: "square" },
        createdAt: at(10),
      }),
    ],
    live: () => [
      msg({ id: "a", imageGeneration: { resolution: "512x512", aspectRatio: "square" }, createdAt: at(20) }),
    ],
  },
];

interface ProviderCase {
  readonly name: string;
  readonly provider: "codex" | "claude";
  readonly stored: () => ConversationMessage[];
  readonly imported: () => ConversationMessage[];
}

const providerCases: ProviderCase[] = [
  {
    name: "generic-identity-dedupe",
    provider: "codex",
    stored: () => [
      msg({ id: "u1", author: "user", turnId: "t1", text: "hi", createdAt: at(5) }),
      msg({ id: "s1", turnId: "t1", text: "hello", createdAt: at(10) }),
    ],
    imported: () => [msg({ id: "i1", turnId: "t1", text: "hello", createdAt: at(10) })],
  },
  {
    name: "generic-id-overlap",
    provider: "codex",
    stored: () => [msg({ id: "x", text: "old", createdAt: at(10) })],
    imported: () => [msg({ id: "x", text: "new", createdAt: at(20) })],
  },
  {
    name: "generic-distinct-kept",
    provider: "codex",
    stored: () => [msg({ id: "s1", turnId: "t1", text: "A", createdAt: at(10) })],
    imported: () => [msg({ id: "i1", turnId: "t1", text: "B", createdAt: at(20) })],
  },
  {
    name: "claude-notices-filtered",
    provider: "claude",
    stored: () => [
      msg({ id: "n1", author: "user", text: "<task-notification>done</task-notification>", createdAt: at(1) }),
      msg({
        id: "n2",
        author: "user",
        text: "This session is being continued from a previous conversation that ran out of context. Summary.",
        createdAt: at(2),
      }),
      msg({ id: "n3", author: "user", text: "<command-name>/clear</command-name>", createdAt: at(3) }),
      msg({ id: "n4", author: "user", text: "[Request interrupted by user]", createdAt: at(4) }),
      msg({
        id: "k1",
        author: "user",
        text: "keep me",
        createdAt: at(5),
        delivery: { id: "d1", status: "completed", position: 1 },
      }),
    ],
    imported: () => [],
  },
  {
    name: "claude-reasoning-canonical",
    provider: "claude",
    stored: () => [
      msg({
        id: "t1:reasoning",
        turnId: "t1",
        itemType: "commentary",
        text: "prefix part-one middle part-two suffix",
        createdAt: at(10),
      }),
    ],
    imported: () => [
      msg({ id: "t1:reasoning:1", turnId: "t1", itemType: "commentary", text: "part-one", createdAt: at(11) }),
      msg({ id: "t1:reasoning:2", turnId: "t1", itemType: "commentary", text: "part-two", createdAt: at(12) }),
      msg({ id: "t1:reasoning:3", turnId: "t1", itemType: "commentary", text: "absent", createdAt: at(13) }),
    ],
  },
  {
    name: "claude-aggregate-answer",
    provider: "claude",
    stored: () => [
      msg({
        id: "t1:assistant",
        turnId: "t1",
        itemType: "agentMessage",
        text: "Narration textAnswer text",
        createdAt: at(10),
      }),
    ],
    imported: () => [
      msg({ id: "t1:narration:1", turnId: "t1", itemType: "commentary", text: "Narration text", createdAt: at(11) }),
      msg({ id: "t1:assistant:1", turnId: "t1", itemType: "agentMessage", text: "Answer text", createdAt: at(12) }),
    ],
  },
  {
    name: "claude-narration-only",
    provider: "claude",
    stored: () => [
      msg({ id: "t1:assistant", turnId: "t1", itemType: "agentMessage", text: "Narration text", createdAt: at(10) }),
    ],
    imported: () => [
      msg({ id: "t1:narration:1", turnId: "t1", itemType: "commentary", text: "Narration ", createdAt: at(11) }),
      msg({ id: "t1:narration:2", turnId: "t1", itemType: "commentary", text: "text", createdAt: at(12) }),
    ],
  },
  {
    name: "claude-parts-already-stored",
    provider: "claude",
    stored: () => [
      msg({ id: "t1:assistant", turnId: "t1", itemType: "agentMessage", text: "NarrationAnswer", createdAt: at(10) }),
      msg({ id: "t1:assistant:1", turnId: "t1", itemType: "commentary", text: "stored part", createdAt: at(11) }),
    ],
    imported: () => [
      msg({ id: "t1:narration:1", turnId: "t1", itemType: "commentary", text: "Narration", createdAt: at(12) }),
      msg({ id: "t1:assistant:1", turnId: "t1", itemType: "agentMessage", text: "Answer", createdAt: at(13) }),
    ],
  },
  {
    name: "claude-plain-merge",
    provider: "claude",
    stored: () => [msg({ id: "s1", text: "stored", createdAt: at(20) })],
    imported: () => [msg({ id: "i1", text: "imported", createdAt: at(10) })],
  },
];

function deliveryContext(overrides: Partial<QueueDelivery>): DeliveryContext {
  return {
    managedAttachments: [],
    delivery: {
      id: "d1",
      messageId: "mint-1",
      recipientAgentId: "agent-1",
      sender: { kind: "user" },
      text: "delivery text",
      attachments: [],
      replyToMessageId: null,
      status: "completed",
      position: 1,
      turnId: null,
      error: null,
      createdAt: at(5),
      ...overrides,
    },
  };
}

const teammateText = [
  "Message from OpenBot teammate Alice (agent-2).",
  "Message ID: msg-1",
  "Please review the draft.",
  "--- collaborator message ---",
  "The draft is ready.",
].join("\n");

interface ThreadCase {
  readonly name: string;
  readonly turn?: { id: string; status?: string; startedAt?: number; baseTime?: number };
  readonly items: () => ThreadItem[];
  readonly itemOffset?: number;
  readonly deliveries?: Map<string, DeliveryContext>;
  readonly messageDeliveries?: Map<string, DeliveryContext>;
}

const threadCases: ThreadCase[] = [
  {
    name: "thread-user-delivery",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [
      {
        type: "userMessage",
        id: "u1",
        clientId: "c1",
        content: [
          { type: "text", text: "hello" },
          { type: "text", text: "world" },
        ],
      },
    ],
    deliveries: new Map([["c1", deliveryContext({})]]),
  },
  {
    name: "thread-user-plain",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [
      {
        type: "userMessage",
        id: "u1",
        content: [
          { type: "text", text: "one" },
          { type: "image", text: "skip me" },
          { type: "text", text: "two" },
        ],
      },
    ],
  },
  {
    name: "thread-user-empty",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [{ type: "userMessage", id: "u1", content: [] }],
  },
  {
    name: "thread-realtime-delegation",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [{ type: "userMessage", id: "u1", content: [{ type: "text", text: "<realtime_delegation>do it" }] }],
  },
  {
    name: "thread-teammate-found",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [{ type: "userMessage", id: "u1", content: [{ type: "text", text: teammateText }] }],
    messageDeliveries: new Map([
      [
        "msg-1",
        deliveryContext({
          id: "d9",
          messageId: "msg-1",
          sender: { kind: "agent", agentId: "agent-2" },
          text: "The draft is ready.",
        }),
      ],
    ]),
  },
  {
    name: "thread-teammate-not-found",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [{ type: "userMessage", id: "u1", content: [{ type: "text", text: teammateText }] }],
  },
  {
    name: "thread-teammate-mismatch",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [{ type: "userMessage", id: "u1", content: [{ type: "text", text: teammateText }] }],
    messageDeliveries: new Map([
      [
        "msg-1",
        deliveryContext({
          id: "d9",
          messageId: "msg-1",
          sender: { kind: "agent", agentId: "agent-2" },
          text: "Different text.",
        }),
      ],
    ]),
  },
  {
    name: "thread-agent-sender-delivery",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [{ type: "userMessage", id: "u1", clientId: "c9", content: [{ type: "text", text: "row text" }] }],
    deliveries: new Map([
      [
        "c9",
        {
          ...deliveryContext({
            id: "d9",
            messageId: "msg-9",
            sender: { kind: "agent", agentId: "agent-2" },
            text: "agent delivery text",
            expectsReply: false,
          }),
          senderTaskId: "task-7",
        },
      ],
    ]),
  },
  {
    name: "thread-agent-messages",
    turn: { id: "t1", status: "interrupted", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [
      { type: "agentMessage", id: "a1", text: "thinking", phase: "commentary" },
      { type: "agentMessage", id: "a2", text: "answer" },
      { type: "agentMessage", id: "a3", text: "" },
    ],
  },
  {
    name: "thread-image-items",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [
      {
        type: "image_generation_call",
        id: "im1",
        revisedPrompt: "a cat",
        resolution: "1024x1024",
        aspectRatio: "square",
        status: "completed",
      },
      { type: "imageGeneration", id: "im2", status: "failed", failure: { message: "boom" } },
    ],
  },
  {
    name: "thread-video-item",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    items: () => [
      {
        type: "videoGeneration",
        id: "v1",
        prompt: "waves",
        duration: 5,
        resolution: "x".repeat(41),
        aspectRatio: "landscape",
        status: "completed",
      },
    ],
  },
  {
    name: "thread-mixed-offset",
    turn: { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
    itemOffset: 10,
    items: () => [
      { type: "userMessage", id: "u1", content: [{ type: "text", text: "first" }] },
      { type: "unknownType", id: "x1" },
      { type: "agentMessage", id: "a1", text: "second" },
    ],
  },
  {
    name: "thread-no-base-time",
    turn: { id: "t1", status: "completed", startedAt: 1767225600 },
    items: () => [{ type: "userMessage", id: "u1", clientId: "c1", content: [{ type: "text", text: "hello" }] }],
    deliveries: new Map([["c1", deliveryContext({ createdAt: at(42) })]]),
  },
];

interface MailboxCase {
  readonly name: string;
  readonly message: () => ConversationMessage;
  readonly mailbox: () => Map<string, ConversationMessage>;
}

const incomingExchange: ConversationMessage["exchange"] = {
  direction: "incoming",
  messageId: "msg-1",
  senderAgentId: "agent-2",
  recipientAgentIds: ["agent-1"],
  replyToMessageId: null,
  deliveries: [],
};

const mailboxCases: MailboxCase[] = [
  {
    name: "mailbox-incoming-hit",
    message: () => msg({ id: "a", exchange: incomingExchange }),
    mailbox: () => new Map([["msg-1", msg({ id: "orig", exchange: incomingExchange })]]),
  },
  {
    name: "mailbox-incoming-miss",
    message: () => msg({ id: "a", exchange: incomingExchange }),
    mailbox: () => new Map(),
  },
  {
    name: "mailbox-delivery-present",
    message: () =>
      msg({ id: "a", exchange: incomingExchange, delivery: { id: "d1", status: "completed", position: 1 } }),
    mailbox: () => new Map([["msg-1", msg({ id: "orig", exchange: incomingExchange })]]),
  },
  {
    name: "mailbox-teammate-hit",
    message: () => msg({ id: "a", author: "user", text: teammateText }),
    mailbox: () =>
      new Map([["msg-1", msg({ id: "orig", author: "user", senderAgentId: "agent-2", text: "The draft is ready." })]]),
  },
  {
    name: "mailbox-teammate-missing",
    message: () => msg({ id: "a", author: "user", text: teammateText }),
    mailbox: () => new Map(),
  },
  {
    name: "mailbox-teammate-mismatch",
    message: () => msg({ id: "a", author: "user", text: teammateText }),
    mailbox: () =>
      new Map([["msg-1", msg({ id: "orig", author: "user", senderAgentId: "agent-2", text: "Different." })]]),
  },
  {
    name: "mailbox-user-plain",
    message: () => msg({ id: "a", author: "user", text: "hello" }),
    mailbox: () => new Map(),
  },
  {
    name: "mailbox-assistant-author",
    message: () => msg({ id: "a", author: "assistant", text: teammateText }),
    mailbox: () =>
      new Map([["msg-1", msg({ id: "orig", author: "user", senderAgentId: "agent-2", text: "The draft is ready." })]]),
  },
];

interface PromptCase {
  readonly name: string;
  readonly context: () => DeliveryContext | null;
  readonly row: () => { id: string; turnId?: string; text: string; createdAt: string };
}

const promptCases: PromptCase[] = [
  {
    name: "prompt-null-context",
    context: () => null,
    row: () => ({ id: "u1", turnId: "t1", text: "hello", createdAt: at(1) }),
  },
  {
    name: "prompt-user-delivery",
    context: () => deliveryContext({}),
    row: () => ({ id: "u1", turnId: "t1", text: "row text", createdAt: at(1) }),
  },
  {
    name: "prompt-agent-delivery-no-reply",
    context: () => ({
      ...deliveryContext({
        id: "d9",
        messageId: "msg-9",
        sender: { kind: "agent", agentId: "agent-2" },
        text: "agent text",
        expectsReply: false,
      }),
      senderTaskId: "task-7",
    }),
    row: () => ({ id: "u1", turnId: "t1", text: "row text", createdAt: at(1) }),
  },
  {
    name: "prompt-agent-attachments-reply",
    context: () =>
      deliveryContext({
        id: "d9",
        messageId: "msg-9",
        sender: { kind: "agent", agentId: "agent-2" },
        text: "see attached",
        replyToMessageId: "m9",
        attachments: [
          {
            id: "f1",
            name: "f.txt",
            size: 3,
            kind: "file",
            mimeType: "text/plain",
            previewKind: "text",
            previewUrl: null,
          },
        ],
      }),
    row: () => ({ id: "u1", turnId: "t1", text: "row text", createdAt: at(1) }),
  },
  {
    name: "prompt-no-turn",
    context: () => null,
    row: () => ({ id: "u1", text: "no turn", createdAt: at(1) }),
  },
];

const baseTimeCases: Array<{
  name: string;
  turn: { id: string; startedAt?: number };
  items: ThreadItem[];
  deliveries: Map<string, DeliveryContext>;
}> = [
  {
    name: "base-time-from-delivery",
    turn: { id: "t1", startedAt: 1767225600 },
    items: [{ type: "userMessage", id: "u1", clientId: "c1", content: [{ type: "text", text: "hi" }] }],
    deliveries: new Map([["c1", deliveryContext({ createdAt: at(42) })]]),
  },
  {
    name: "base-time-from-started-at",
    turn: { id: "t1", startedAt: 1767225600 },
    items: [{ type: "userMessage", id: "u1", content: [{ type: "text", text: "hi" }] }],
    deliveries: new Map(),
  },
  {
    name: "base-time-invalid-delivery-date",
    turn: { id: "t1", startedAt: 1767225600 },
    items: [{ type: "userMessage", id: "u1", clientId: "c1", content: [{ type: "text", text: "hi" }] }],
    deliveries: new Map([["c1", deliveryContext({ createdAt: "not-a-date" })]]),
  },
];

const finder = (deliveries: ReadonlyMap<string, DeliveryContext> | undefined) => (id: string) =>
  deliveries?.get(id) ?? null;
const cases = [
  ...mergeCases.map(({ name, stored, live }) => ({
    name,
    run: (): unknown => mergeConversationSnapshots(snapshotOf(stored()), snapshotOf(live())).messages,
  })),
  ...providerCases.map(({ name, provider, stored, imported }) => ({
    name,
    run: () => mergeProviderHistoryMessages(stored(), imported(), provider),
  })),
  ...threadCases.map((entry) => ({
    name: entry.name,
    run: () =>
      messagesFromThreadItems(
        "agent-1",
        entry.turn ?? { id: "t1", status: "completed", baseTime: Date.UTC(2026, 0, 1) },
        entry.items(),
        entry.itemOffset ?? 0,
        finder(entry.deliveries),
        finder(entry.messageDeliveries),
      ),
  })),
  ...["failed", "interrupted", "completed", "running", ""].map((status) => ({
    name: `normalize:${status}`,
    run: () => normalizeCompletionStatus(status),
  })),
  ...mailboxCases.map(({ name, message, mailbox }) => ({ name, run: () => isMailboxMessageCopy(message(), mailbox()) })),
  ...promptCases.map(({ name, context, row }) => ({ name, run: () => promptMessage(context(), row()) })),
  ...baseTimeCases.map(({ name, turn, items, deliveries }) => ({
    name,
    run: () => threadTurnBaseTime(turn, items, finder(deliveries)),
  })),
  {
    name: "new-message-wrapper",
    run: () => {
      const { createdAt, ...message } = newAssistantMessage("n2", "t1");
      return { ...message, hasDate: !Number.isNaN(Date.parse(createdAt)) };
    },
  },
];

const outDir = join(import.meta.dir, "..", ".openbot-build", "conversation-merge-native-e2e");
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
  throw new Error(`${report.failed} conversation-merge-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
