import test from 'node:test';
import { strict as assert } from 'node:assert';
import { violations } from './check-client-boundaries.mjs';

const view = 'features/pane/index.tsx';
const useCases = [
  'import { mutate as write } from "swr"',
  'import * as swr from "swr"',
  'import { getProjects as list } from "@/client/application/projects/catalog"',
  'fetch("/x")', 'window.fetch("/x")', 'const request = globalThis.fetch',
  'const { fetch: get } = window', 'const fx = self["fetch"]', 'new WebSocket(url)',
  'new RTCPeerConnection()', 'const EventStream = EventSource', 'new XMLHttpRequest()',
  'navigator.sendBeacon(url)', 'new WebTransport(url)', 'const Socket = window["WebSocket"]',
  'const api = "/api/v1/projects"', 'const url = `${origin}/api/backend/${path}`',
  'const k = session?.access_token', 'const { refresh_token: t } = session',
  'const key = process.env.NEXT_PUBLIC_SUPABASE_ANON_KEY', 'const s = supabase.auth.getSession()',
  'import sdk from "@supabase/ssr"', 'import { createClient } from "@supabase/supabase-js"',
  'import http from "node:https"', 'const request = require("axios")', 'import("ws")',
  'import { createScopesApi } from "@puppyone/cloud-core"', 'import("../../packages/cloud-core/src/transport")',
  'import { raw } from "@/client/server_access/api"', 'export * from "@/client/cloud_access/api"',
  'import("@/client/application/../bindings/runtime")', 'import("../../client/browser/http.ts?raw")',
  'export { accessToken } from "@/client/browser/credentials"', 'import(path)',
  'import client from "@/packages/client-wasm/client_core"', 'import("@/packages/ssh-wasm/ssh_core")',
  'const f = require("@/client/application/files/session")', 'import "@/client/application/personal/admission"',
  'import "@/client/bindings/loginLease"', 'import "@/lib/server-env"',
  'import "@/app/api/_shared/transfer"', 'import "@/app/auth/_shared/serverClient"',
];
for (const code of useCases) {
  test(`views cannot bypass Application with ${code}`, () => {
    assert.ok(violations(view, code).some(issue => issue.startsWith(view + ':1:')));
  });
}

const forbidden = [
  [view, 'import { limitedDeployment } from "@/lib/deployment"'],
  [view, 'export { refreshDeployment } from "@/client/application/deployment"'],
  [view, 'import { watchPersonalComputers as subscribe } from "@/client/application/computers"'],
  [view, 'import("@/client/application/computers")'],
  [view, 'import { usePersonalComputers } from "@/features/ade/store/usePersonalComputers"'],
  ['features/ade/store/adeRuntime.tsx', 'import { useProjects as cloud } from "@/lib/hooks/useData"'],
  ['features/ade/sidebar/Menu.tsx', 'export * from "@/lib/hooks/useData"'],
  ['hooks/useData.ts', 'export * from "../client/browser/http";'],
  ['app/api/new/route.ts', 'fetch("/api/v1/hosts")'],
  ['app/auth/callback/route.ts', '"use client";'],
  ['app/layout.tsx', '"use client"; import "@/lib/server-deployment"'],
  ['client/application/devices.ts', 'fetch("/x")'],
  ['client/application/test.ts', 'import "@/features/ade"'],
  ['client/application/test.ts', 'import "@/client/browser/credentials"'],
  ['client/application/test.ts', 'import "@/client/browser/http"'],
  ['client/application/test.ts', 'export * from "../cloud_access/api"'],
  ['client/application/test.ts', 'import { raw as send } from "../server_access/api"; export { send as run };'],
  ['client/application/test.ts', 'import { raw } from "../server_access/api"; export const send = raw;'],
  ['client/application/test.ts', 'import { loadClient } from "../bindings/runtime"; export default loadClient;'],
  ['client/server_access/screen/test.ts', 'import { openSocket } from "../../browser/realtime";'],
  ['client/server_access/test.ts', 'import "../cloud_access/api"'],
  ['client/cloud_access/test.ts', 'import "../server_access/api"'],
  ['client/browser/credentials.ts', 'import { start } from "../application/auth";'],
  ['client/browser/account/login.ts', 'export * from "../../cloud_access/api"'],
  ['client/application/account/index.ts', 'import { login } from "../../browser/account/login"'],
  ['client/cloud_access/hosts.ts', 'import { currentLogin } from "../application/login"'],
  ['client/server_access/screen/test.ts', 'import type { Ticket } from "../../application/screen"'],
  ['client/bindings/session.ts', 'import("../server_access/api")'],
  ['client/bindings/session.ts', 'import("../application/account")'],
  ['client/server_access/test.ts', 'import { retireLogin as reset } from "../bindings/loginLease"'],
  ['client/application/a.ts', 'import * as login from "../bindings/loginLease"'],
  ['client/browser/account/login.ts', 'import "../../application/index"'],
  ['client/application/account/index.ts', 'export * from "../../cloud_access/account"'],
  ['client/application/other.ts', 'import { openCloudAccount } from "../cloud_access/account"'],
  ['client/application/other.ts', 'import { admitAccount } from "../bindings/account"'],
  ['client/cloud_access/other.ts', 'import { initializeSignIn as login } from "../bindings/api"'],
  ['client/server_access/other.ts', 'import "../cloud_access"'],
  ['client/browser/unregistered.ts', 'fetch("/x")'],
  ['client/browser/http.ts', 'new WebSocket(url)'],
  ['packages/cloud-core/src/service.ts', 'fetch("/x")'],
  ['shared-ui/src/editor/viewers/Document.tsx', 'fetch(fileUrl)'],
];
for (const [file, code] of forbidden) {
  test(`rejects ${code} in ${file}`, () => assert.notEqual(violations(file, code).length, 0));
}

test('allows typed actions, comments, DTOs, admitted adapters and exact server exceptions', () => {
  const allowed = [
    [view, 'import { type PersonalComputerRow, lastOnlineTime } from "@/client/application/computers"'],
    ['features/ade/store/usePersonalComputers.ts', 'import { watchPersonalComputers } from "@/client/application/computers"'],
    ['features/ade/store/useComputerCatalog.ts', 'import { useProjects } from "@/lib/hooks/useData"'],
    ['features/ade/store/adeRuntime.tsx', 'import { refreshProjects } from "@/lib/hooks/useData"'],
    ['contexts/Deployment.tsx', 'import { refreshDeployment } from "@/client/application/deployment"'],
    [view, 'import { listDir } from "@/client/application/repository/published"; await listDir(project);'],
    [view, '// fetch("/api/v1/hosts")\nconst message = "WebSocket disconnected";'],
    ['client/server_access/screen/personal.ts', 'import { createPeer } from "../../browser/realtime";'],
    ['client/application/files.ts', 'import { raw } from "../server_access/api";'],
    ['client/server_access/t.ts', 'import type { ScreenSessionTicket } from "../bindings/screenTicket"'],
    ['client/browser/http.ts', 'import { currentLogin } from "../bindings/loginLease"'],
    ['client/browser/credentials.ts', 'import { observeLogin } from "../bindings/loginLease"'],
    ['client/application/account/index.ts', 'import { openCloudAccount } from "../../cloud_access/account"'],
    ['client/cloud_access/account.ts', 'import { createBrowserLogin } from "../browser/account/login"'],
    ['client/browser/http.ts', 'await fetch(url)'],
    ['client/browser/realtime.ts', 'new RTCPeerConnection(config)'],
    ['app/api/_shared/transfer.ts', 'await fetch(url)'],
    ['app/layout.tsx', 'import "@/lib/server-deployment"'],
    ['client/browser/credentials.ts', 'import { createBrowserClient } from "@supabase/ssr"'],
    ['client/server_access/test.ts', 'const pending: WebSocket | null = null;'],
  ];
  for (const [file, code] of allowed) assert.deepEqual(violations(file, code), []);
});
