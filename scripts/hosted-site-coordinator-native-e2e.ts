import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { HostedSiteSummary } from "@openbot/contracts/ipc";
import { type HostedSiteMutationContext, hostedSiteEvent } from "../src/backend/agent/hosted-site-coordinator";

const outDir = join(import.meta.dir, "..", ".openbot-build", "hosted-site-coordinator-native-e2e");
mkdirSync(outDir, { recursive: true });

const results: Array<{ name: string; pass: boolean; nativeUsed: boolean }> = [];

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function record(name: string, pass: boolean): void {
  results.push({ name, pass, nativeUsed: true });
}

function throwsWith(name: string, run: () => unknown, message: string): void {
  try {
    run();
    record(name, false);
  } catch (error) {
    record(name, error instanceof Error && error.message === message);
  }
}

function siteOf(overrides: Partial<HostedSiteSummary> = {}): HostedSiteSummary {
  return {
    id: "site-1",
    hostname: "mysite.openbot.site",
    url: "https://mysite.openbot.site/",
    title: "My Site",
    description: "Site description",
    framework: "vanilla",
    status: "active",
    fileCount: 1,
    size: 10,
    expiresAt: null,
    updatedAt: "2026-01-01T00:00:00.000Z",
    serverId: null,
    ...overrides,
  };
}

function detailsOf(
  overrides: Partial<{ siteId: string | null; title: string; hostname: string | null; url: string | null }> = {},
) {
  return {
    siteId: "site-1",
    title: "My Site",
    hostname: "mysite.openbot.site",
    url: "https://mysite.openbot.site/",
    ...overrides,
  };
}

const publishParsed = hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: {
  sourcePath: "  /tmp/site  ",
  title: "  My Site  ",
  description: "  Description  ",
  spaFallback: true,
} });
record(
  "approval-args:publish",
  same(publishParsed, {
    action: "publish",
    siteId: null,
    publish: { sourcePath: "/tmp/site", title: "My Site", description: "Description", spaFallback: true },
    replace: null,
  }),
);

const publishNoSpa = hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: {
  sourcePath: "/tmp/site",
  title: "My Site",
  description: "Description",
} });
record(
  "approval-args:publish-no-spa",
  same(publishNoSpa, {
    action: "publish",
    siteId: null,
    publish: { sourcePath: "/tmp/site", title: "My Site", description: "Description" },
    replace: null,
  }),
);

const replaceParsed = hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "replace_site", arguments: {
  sourcePath: "/tmp/site",
  title: "New Title",
  description: "Desc",
  siteId: "  site-1  ",
  spaFallback: false,
} });
record(
  "approval-args:replace",
  same(replaceParsed, {
    action: "replace",
    siteId: "site-1",
    publish: null,
    replace: {
      sourcePath: "/tmp/site",
      title: "New Title",
      description: "Desc",
      spaFallback: false,
      siteId: "site-1",
    },
  }),
);

const deleteParsed = hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "delete_site", arguments: { siteId: " site-1 " } });
record(
  "approval-args:delete",
  same(deleteParsed, { action: "delete", siteId: "site-1", publish: null, replace: null }),
);

const mutationDelete = hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "mutation", action: "delete", arguments: { siteId: "site-1", title: "ignored" } });
record(
  "mutation-args:delete",
  same(mutationDelete, { action: "delete", siteId: "site-1", publish: null, replace: null }),
);
record(
  "mutation-args:publish",
  same(hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "mutation", action: "publish", arguments: { sourcePath: "/tmp/a", title: "T", description: "D" } }), {
    action: "publish",
    siteId: null,
    publish: { sourcePath: "/tmp/a", title: "T", description: "D" },
    replace: null,
  }),
);
record(
  "mutation-args:replace",
  same(hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "mutation", action: "replace", arguments: { sourcePath: "/tmp/a", title: "T", description: "D", siteId: "site-1" } }), {
    action: "replace",
    siteId: "site-1",
    publish: null,
    replace: { sourcePath: "/tmp/a", title: "T", description: "D", siteId: "site-1" },
  }),
);

throwsWith(
  "approval-args:missing-record",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: null }),
  "Hosted site arguments are required.",
);
throwsWith("approval-args:delete-missing", () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "delete_site", arguments: {} }), "siteId is required.");
throwsWith(
  "approval-args:delete-long",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "delete_site", arguments: { siteId: "x".repeat(129) } }),
  "siteId is too long.",
);
throwsWith(
  "approval-args:publish-missing-source",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: { title: "T", description: "D" } }),
  "sourcePath is required.",
);
throwsWith(
  "approval-args:publish-blank-title",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: { sourcePath: "/a", title: "   ", description: "D" } }),
  "title is required.",
);
throwsWith(
  "approval-args:publish-long-title",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: { sourcePath: "/a", title: "😀".repeat(61), description: "D" } }),
  "title is too long.",
);
throwsWith(
  "approval-args:publish-missing-description",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: { sourcePath: "/a", title: "T" } }),
  "description is required.",
);
throwsWith(
  "approval-args:publish-null-spa",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: { sourcePath: "/a", title: "T", description: "D", spaFallback: null } }),
  "spaFallback must be a boolean.",
);
throwsWith(
  "approval-args:publish-number-spa",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: { sourcePath: "/a", title: "T", description: "D", spaFallback: 1 } }),
  "spaFallback must be a boolean.",
);
throwsWith(
  "approval-args:replace-missing-site",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "replace_site", arguments: { sourcePath: "/a", title: "T", description: "D" } }),
  "siteId is required.",
);
throwsWith(
  "mutation-args:missing-record",
  () => hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "mutation", action: "delete", arguments: [] }),
  "Hosted site arguments are required.",
);

const publishDetails = hostedSiteEvent<{ reason: string }>({ op: "approvalDetails", tool: "publish_site", parsed: publishNoSpa, site: null });
record(
  "approval-details:publish",
  same(publishDetails, {
    reason: 'Publish "My Site" as a public site on openbot.site.',
    permissions: { fileSystem: { read: ["/tmp/site"], write: [] }, network: true },
    eventDetails: { siteId: null, title: "My Site", hostname: null, url: null },
  }),
);

const quotedParsed = hostedSiteEvent<object>({ op: "parseSiteArguments", mode: "approval", tool: "publish_site", arguments: {
  sourcePath: "/tmp/site",
  title: 'He said "hi"',
  description: "D",
} });
record(
  "approval-details:publish-json-title",
  same(
    hostedSiteEvent<{ reason: string }>({ op: "approvalDetails", tool: "publish_site", parsed: quotedParsed, site: null }).reason,
    'Publish "He said \\"hi\\"" as a public site on openbot.site.',
  ),
);

const site = siteOf();
record(
  "approval-details:delete",
  same(hostedSiteEvent<{ reason: string }>({ op: "approvalDetails", tool: "delete_site", parsed: deleteParsed, site: site }), {
    reason: "Delete mysite.openbot.site from openbot.site.",
    permissions: { fileSystem: { read: [], write: [] }, network: true },
    eventDetails: detailsOf(),
  }),
);
record(
  "approval-details:replace",
  same(hostedSiteEvent<{ reason: string }>({ op: "approvalDetails", tool: "replace_site", parsed: replaceParsed, site: site }), {
    reason: 'Replace mysite.openbot.site with "New Title".',
    permissions: { fileSystem: { read: ["/tmp/site"], write: [] }, network: true },
    eventDetails: detailsOf({ title: "New Title" }),
  }),
);
const titledDetails = (title: string) =>
  hostedSiteEvent<{ eventDetails: { title: string } }>({
    op: "approvalDetails",
    tool: "delete_site",
    parsed: deleteParsed,
    site: siteOf({ title }),
  }).eventDetails;
record("approval-details:nbsp-title", titledDetails("\u00a0").title === "mysite.openbot.site");
record("approval-details:spanish-title", titledDetails("\u00a0Canción “año” 😀").title === "Canción “año” 😀");

const deleteResult = hostedSiteEvent<object>({ op: "mutationResult", action: "delete", siteId: "site-1", site: null, eventDetails: detailsOf() });
record(
  "mutation-result:delete",
  same(deleteResult, {
    response: { success: true, contentItems: [{ type: "inputText", text: '{"deleted":true,"siteId":"site-1"}' }] },
    eventDetails: detailsOf(),
  }),
);
record(
  "mutation-result:publish",
  same(hostedSiteEvent<object>({ op: "mutationResult", action: "publish", siteId: null, site: site, eventDetails: null }), {
    response: { success: true, contentItems: [{ type: "inputText", text: JSON.stringify(site) }] },
    eventDetails: detailsOf(),
  }),
);
record(
  "mutation-result:replace",
  same(hostedSiteEvent<object>({ op: "mutationResult", action: "replace", siteId: "custom-id", site: site, eventDetails: null }), {
    response: { success: true, contentItems: [{ type: "inputText", text: JSON.stringify(site) }] },
    eventDetails: detailsOf({ siteId: "custom-id" }),
  }),
);

const siteDetailCases: readonly {
  readonly name: string;
  readonly site?: Partial<HostedSiteSummary>;
  readonly siteId?: string;
  readonly expected: Parameters<typeof detailsOf>[0];
}[] = [
  { name: "blank-title", site: { title: "   " }, expected: { title: "mysite.openbot.site" } },
  {
    name: "other-domain",
    site: { title: "", hostname: "example.com", url: "https://example.com/" },
    expected: { title: "example.com", hostname: null, url: null },
  },
  { name: "long-title", site: { title: "t".repeat(200) }, expected: { title: "t".repeat(120) } },
  { name: "padded-title", site: { title: "  Hello World  " }, expected: { title: "Hello World" } },
  {
    name: "uppercase-hostname",
    site: { hostname: "MySite.openbot.site", url: "https://MySite.openbot.site/" },
    expected: { hostname: null, url: null },
  },
  { name: "http-url", site: { url: "http://mysite.openbot.site/" }, expected: { hostname: null, url: null } },
  { name: "other-host-url", site: { url: "https://other.openbot.site/" }, expected: { hostname: null, url: null } },
  {
    name: "hostname-with-port",
    site: { hostname: "mysite.openbot.site:8080", url: "https://mysite.openbot.site:8080/" },
    expected: { hostname: null, url: null },
  },
  {
    name: "default-port-url",
    site: { url: "https://mysite.openbot.site:443/" },
    expected: { url: "https://mysite.openbot.site:443/" },
  },
  { name: "query-url", site: { url: "https://mysite.openbot.site/?a=1" }, expected: { hostname: null, url: null } },
  {
    name: "empty-query-url",
    site: { url: "https://mysite.openbot.site/?" },
    expected: { url: "https://mysite.openbot.site/?" },
  },
  { name: "spaced-site-id", siteId: "  spaced-id  ", expected: { siteId: "spaced-id" } },
  { name: "long-site-id", siteId: "x".repeat(129), expected: { siteId: null } },
];
for (const { name, site: overrides, siteId = null, expected } of siteDetailCases) {
  const { eventDetails } = hostedSiteEvent<{ eventDetails: object }>({
    op: "mutationResult",
    action: siteId === null ? "publish" : "replace",
    siteId,
    site: siteOf(overrides),
    eventDetails: null,
  });
  record(`site-details:${name}`, same(eventDetails, detailsOf(expected)));
}

const context: HostedSiteMutationContext = {
  agentId: "agent-1",
  operationId: "op-1",
  action: "publish",
  params: {
    threadId: "thread-1",
    turnId: "turn-1",
    callId: "op-1",
    namespace: "openbot",
    tool: "publish_site",
    arguments: {},
  },
  eventDetails: detailsOf({ siteId: null, hostname: null, url: null }),
};

const successDetails = detailsOf();

const runningPlan = hostedSiteEvent<object>({ op: "appendEventPlan", context, status: "running", details: context.eventDetails, threadId: "thread-public-1", createdAt: "2026-01-01T00:00:00.000Z" });
record(
  "append-event:running",
  same(runningPlan, {
    append: {
      agentId: "agent-1",
      threadId: "thread-public-1",
      message: {
        id: "hosted-site-event:op-1:running",
        turnId: "turn-1",
        author: "system",
        source: "system",
        text: JSON.stringify(context.eventDetails),
        createdAt: "2026-01-01T00:00:00.000Z",
        status: "completed",
        itemType: "hosted-site-event:publish:running:op-1",
      },
      eventType: "hosted-site.publish-running",
      commandId: "hosted-site-event:agent-1:op-1:running",
      detail: { action: "publish", status: "running", operationId: "op-1", siteId: null },
    },
    activeEvent: {
      agentId: "agent-1",
      threadId: "thread-public-1",
      turnId: "turn-1",
      createdAt: "2026-01-01T00:00:00.000Z",
      event: { action: "publish", status: "running", operationId: "op-1", ...context.eventDetails },
    },
  }),
);
const succeededPlan = hostedSiteEvent<object>({ op: "appendEventPlan", context, status: "succeeded", details: successDetails, threadId: "thread-public-1", createdAt: "2026-01-02T00:00:00.000Z" });
record(
  "append-event:succeeded",
  same(succeededPlan, {
    append: {
      agentId: "agent-1",
      threadId: "thread-public-1",
      message: {
        id: "hosted-site-event:op-1:succeeded",
        turnId: "turn-1",
        author: "system",
        source: "system",
        text: JSON.stringify(successDetails),
        createdAt: "2026-01-02T00:00:00.000Z",
        status: "completed",
        itemType: "hosted-site-event:publish:succeeded:op-1",
      },
      eventType: "hosted-site.publish-succeeded",
      commandId: "hosted-site-event:agent-1:op-1:succeeded",
      detail: { action: "publish", status: "succeeded", operationId: "op-1", siteId: "site-1" },
    },
    activeEvent: null,
  }),
);
throwsWith(
  "append-event:invalid-details",
  () => hostedSiteEvent<object>({ op: "appendEventPlan", context, status: "running", details: detailsOf({ title: "" }), threadId: "thread-public-1", createdAt: "2026-01-01T00:00:00.000Z" }),
  "Valid hosted site event details are required.",
);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} hosted site coordinator case(s) differ. See ${join(outDir, "report.json")}`);
}
