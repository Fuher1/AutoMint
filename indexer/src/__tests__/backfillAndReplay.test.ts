import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { IndexerDb } from "../db.js";
import { makeDecoder } from "../events.js";
import { Poller } from "../poller.js";
import type { GetEventsResult, RawRpcEvent, RpcClient } from "../rpc.js";
import {
  CMAR,
  CTOK,
  G1,
  addr,
  i128,
  makeRawEvent,
  sym,
  testConfig,
  toRawRpcEvent,
  u64,
  vec,
} from "./helpers.js";

let directory: string | undefined;
let dbs: IndexerDb[] = [];

function tmpDb(): { path: string; open: () => IndexerDb } {
  directory ??= mkdtempSync(join(tmpdir(), "automint-backfill-"));
  const path = join(directory, "indexer.sqlite");
  return {
    path,
    open: () => {
      const db = new IndexerDb(path);
      dbs.push(db);
      return db;
    },
  };
}

afterEach(() => {
  for (const db of dbs) {
    try {
      db.close();
    } catch {
      /* already closed */
    }
  }
  dbs = [];
  if (directory) rmSync(directory, { recursive: true, force: true });
  directory = undefined;
});

describe("marketplace migration replays history in pages (#1444)", () => {
  it("rebuilds every listing even when history spans several pages", () => {
    const { open } = tmpDb();
    const decoder = makeDecoder(testConfig());
    const COUNT = 1_250; // > two replay pages
    const decoded = Array.from({ length: COUNT }, (_, i) =>
      decoder.decode(
        makeRawEvent({
          contractId: CMAR,
          topics: [sym("listed"), addr(G1), u64(i + 1)],
          value: vec([u64(10), i128(500), addr(CTOK)]),
          ledger: 100 + i,
          seq: i,
          closedAt: new Date().toISOString(),
        }),
      ),
    );

    const first = open();
    first.insertEvents(decoded);
    first.raw.prepare("DELETE FROM aggregates WHERE key = 'marketplace_schema'").run();
    first.raw.prepare("DELETE FROM listings").run();
    first.close();

    const second = open(); // opening re-runs the migration
    expect(second.countActiveListings()).toBe(COUNT);
  });
});

/** An RPC client that streams pages through `onPage`, like the real one. */
class PagedRpc implements RpcClient {
  public pagesServed = 0;
  constructor(
    private readonly pages: RawRpcEvent[][],
    private readonly failOnPage?: number,
  ) {}

  async getOldestLedger(): Promise<number> {
    return 1;
  }

  async getEvents(opts: {
    onPage?: (page: GetEventsResult) => void | Promise<void>;
  }): Promise<GetEventsResult> {
    let latest = 0;
    for (const events of this.pages) {
      if (this.failOnPage !== undefined && this.pagesServed === this.failOnPage) {
        throw new Error("rpc crashed mid-backfill");
      }
      this.pagesServed += 1;
      latest = Math.max(latest, ...events.map((e) => e.ledger));
      await opts.onPage?.({ events, latestLedger: latest });
    }
    return { events: [], latestLedger: latest };
  }
}

function mint(ledger: number, seq = 0): RawRpcEvent {
  return toRawRpcEvent(
    makeRawEvent({
      contractId: CTOK,
      topics: [sym("mint"), addr(G1)],
      value: i128(10),
      ledger,
      seq,
      closedAt: "2024-01-01T00:00:00Z",
    }),
  );
}

describe("backfill makes durable progress per page (#1445)", () => {
  const config = testConfig();
  const quiet = () => {};

  it("keeps earlier pages and a safe checkpoint when the backfill fails part-way", async () => {
    const { open } = tmpDb();
    const db = open();
    const pages = [
      [mint(1000), mint(1001)],
      [mint(1002), mint(1003)],
      [mint(1004)],
    ];
    const rpc = new PagedRpc(pages, 2); // crashes before serving page 3
    const poller = new Poller({ rpc, db, config, log: quiet });

    await expect(poller.pollOnce()).rejects.toThrow("rpc crashed");

    // Pages 1-2 survived the crash, and the checkpoint stops one ledger short
    // of the last page's final ledger so a split ledger is re-fetched.
    expect(db.countEvents()).toBe(4);
    expect(db.getCheckpoint()).toBe(1002);
  });

  it("resumes after the crash without double-counting", async () => {
    const { open } = tmpDb();
    const db = open();
    const first = new PagedRpc([[mint(1000), mint(1001)], [mint(1002)]], 1);
    await expect(new Poller({ rpc: first, db, config, log: quiet }).pollOnce()).rejects.toThrow();

    // The next run re-fetches from the checkpoint; overlap is dropped by id.
    const second = new PagedRpc([[mint(1001), mint(1002)], [mint(1003)]]);
    const res = await new Poller({ rpc: second, db, config, log: quiet }).pollOnce();

    expect(db.countEvents()).toBe(4);
    expect(res.fetched).toBe(3);
    expect(res.inserted).toBe(2);
    expect(db.getCheckpoint()).toBe(1003);
  });
});
