// src/federation/mcp-tools.mjs —— 跨平台联邦通信 4 个标准 MCP 工具定义与分派器
// ============================================================================
// 供 src/adapters/mcp-tools.mjs 统一挂载，覆盖：
//   1. soul_federation_peers  （只读：查全网平台节点、在线态、传输方式、能力与拓扑摘要）
//   2. soul_federation_send   （写：跨平台发信 / 派任务 / 任务交接 / 广播）
//   3. soul_federation_inbox  （读/可选签收：拉取发给本平台的协作消息与任务）
//   4. soul_federation_reply  （写：回复并自动路由回源平台，保留 correlationId）

import {
  FEDERATION_MESSAGE_KINDS,
  FEDERATION_PRIORITIES,
  hasWave7CoordinationIntent,
} from './mesh.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';

export const FEDERATION_MCP_TOOL_NAMES = Object.freeze([
  'soul_federation_peers',
  'soul_federation_send',
  'soul_federation_inbox',
  'soul_federation_reply',
]);

export const FEDERATION_MCP_TOOL_DEFS = Object.freeze([
  {
    name: 'soul_federation_peers',
    description:
      '查询全网联邦节点与能力注册表（只读）。汇聚在线 WS 宿主（如 DSH）、五平台宿主（dsh / antigravity / claude-code / codex / zcode）以及通过 MCP/HTTP 签到过的活跃平台（如 mobile / aurabot / 多实例 AgentSoul），返回状态（online/standby/offline）、传输方式（ws-push/mcp-inbox/http）、未读数与能力标签。',
    inputSchema: {
      type: 'object',
      properties: {
        includeTopology: {
          type: 'boolean',
          description: '可选：true 时同时返回跨平台通信边与统计拓扑（nodes/edges/stats）',
        },
        includeWorkspaces: {
          type: 'boolean',
          description: '可选：true 时同时返回各宿主专属通信工作区与活跃会话路由映射',
        },
      },
    },
  },
  {
    name: 'soul_federation_send',
    description:
      '跨平台向其他宿主/实例发送协作消息、派发任务、交接上下文或全网广播。支持指定 workspace / sessionId 真实投递到目标宿主（antigravity / dsh / native）对应工作区会话，目标会话不存在时自动在指定工作区拉起新会话自愈承接并返回 resolvedSessionId。自动执行防环路校验与强制宪章脱敏闸。',
    inputSchema: {
      type: 'object',
      properties: {
        fromPeer: {
          type: 'string',
          description: '发送方节点 ID（如 antigravity / claude-code / dsh / codex / zcode / mobile）',
        },
        toPeer: {
          type: 'string',
          description: '接收方节点 ID，或填 broadcast 向所有其他活跃平台扇出广播（自动排除发送方）',
        },
        workspace: {
          type: 'string',
          description: '可选：目标宿主专属通信工作区路径/标识（提供时启用真实会话路由与指定工作区自愈）',
        },
        projectId: {
          type: 'string',
          description: '可选：Antigravity 等宿主的 projectId（不填时优先取 workspace 或宿主默认配置）',
        },
        sessionId: {
          type: 'string',
          description: '可选：目标宿主的具体会话 ID；找不到/已归档且 autoHeal!=false 时自动在指定工作区拉起新会话承接',
        },
        autoHeal: {
          type: 'boolean',
          description: '可选：目标 sessionId 失效时是否在指定工作区自动拉起新会话自愈（默认 true）',
        },
        deliverToSession: {
          type: 'boolean',
          description: '可选：true 时强制通过跨宿主会话路由器直投到目标宿主活跃/默认会话',
        },
        kind: {
          type: 'string',
          enum: [...FEDERATION_MESSAGE_KINDS],
          description: '消息类型：message | task | handoff | reply | event（默认 message）',
        },
        title: {
          type: 'string',
          description: '可选：简洁标题（最长 200 字，自动脱敏）',
        },
        body: {
          type: 'string',
          description: '消息或任务正文内容（自动经宪章脱敏闸处理）',
        },
        payload: {
          type: 'object',
          description: '可选：结构化载荷（如文件路径、工单号、任务参数；敏感键自动打码）',
        },
        priority: {
          type: 'string',
          enum: [...FEDERATION_PRIORITIES],
          description: '优先级：low | normal | high | urgent（默认 normal）',
        },
        correlationId: {
          type: 'string',
          description: '可选：关联同一协作链路的 correlationId（不填自动生成）',
        },
        hops: {
          type: 'integer',
          description: '可选：当前转发跳数（默认 0，>= maxHops 硬拒防死循环）',
        },
        maxHops: {
          type: 'integer',
          description: '可选：最大允许跳数（默认 3，上限 10）',
        },
        routeTrace: {
          type: 'array',
          items: { type: 'string' },
          description: '可选：已经过的节点链，若包含 toPeer 将触发 LOOP_PREVENTED 硬拒',
        },
        coordinationVersion: {
          type: 'string',
          description: '可选：Wave 7 跨宿主协调协议版本（如 coord-v1）；设置后强制分流至协调引擎，绝不降级旧投递',
        },
        originInstanceId: {
          type: 'string',
          description: '可选：Wave 7 来源宿主实例 ID（由已认证上下文绑定核验）',
        },
        targetInstanceId: {
          type: 'string',
          description: '可选：Wave 7 目标宿主实例 ID',
        },
        targetChannel: {
          type: 'string',
          description: '可选：Wave 7 目标任务频道标识',
        },
      },
      required: ['toPeer'],
    },
  },
  {
    name: 'soul_federation_inbox',
    description:
      '收取发往指定平台的跨平台协作消息/任务信箱。支持只查未读、按类型过滤、可选自动标记已读（markRead）或顺手签收指定消息（ackMessageId）。',
    inputSchema: {
      type: 'object',
      properties: {
        peer: {
          type: 'string',
          description: '当前平台节点 ID（如 claude-code / antigravity / codex / zcode / dsh）',
        },
        unreadOnly: {
          type: 'boolean',
          description: '是否只看未读消息（默认 true）',
        },
        limit: {
          type: 'integer',
          description: '最多返回条数（默认 20，上限 200）',
        },
        markRead: {
          type: 'boolean',
          description: '可选：true 时将返回的消息标记为已读（默认 false，保持只读）',
        },
        kind: {
          type: 'string',
          enum: [...FEDERATION_MESSAGE_KINDS],
          description: '可选：仅过滤指定类型（如 task / handoff / reply）',
        },
        ackMessageId: {
          type: 'string',
          description: '可选：顺手签收一条已处理完成的 messageId',
        },
      },
      required: ['peer'],
    },
  },
  {
    name: 'soul_federation_reply',
    description:
      '回复一条跨平台协作消息或任务，自动沿原消息的 fromPeer 路由回源平台并延续 correlationId 与 replyTo，同时将原消息标记为 acked。',
    inputSchema: {
      type: 'object',
      properties: {
        messageId: {
          type: 'string',
          description: '要回复的原消息 id（必填）',
        },
        fromPeer: {
          type: 'string',
          description: '可选：回复方节点 ID（不填默认使用原消息的 toPeer）',
        },
        body: {
          type: 'string',
          description: '回复正文或任务执行结论（自动脱敏）',
        },
        title: {
          type: 'string',
          description: '可选：回复标题（默认 Re: <原标题>）',
        },
        status: {
          type: 'string',
          description: '可选：任务处理结果状态（如 completed / rejected / partial / in-progress，默认 completed）',
        },
        result: {
          description: '可选：结构化结果对象或摘要（自动深度脱敏）',
        },
        payload: {
          type: 'object',
          description: '可选：附带结构化载荷（自动深度脱敏）',
        },
      },
      required: ['messageId'],
    },
  },
]);

const TOOL_NAME_SET = new Set(FEDERATION_MCP_TOOL_NAMES);

export function isFederationMcpTool(name) {
  return TOOL_NAME_SET.has(String(name || ''));
}

/**
 * 分派执行 4 个联邦 MCP 工具。
 * 约定：若 name 不属于联邦工具返回 null；命中时返回 JSON 字符串（与 src/adapters/mcp-tools.mjs 一致）。
 */
export async function handleFederationMcpTool(
  name,
  args,
  { mesh, sessionRouter = null, coordination = null, readonly = undefined, authContext = null } = {},
) {
  const toolName = String(name || '');
  if (!TOOL_NAME_SET.has(toolName)) return null;

  if (!mesh) {
    return JSON.stringify({
      ok: false,
      code: 'FEDERATION_UNAVAILABLE',
      error: '联邦通信总线未挂载（mesh 实例缺失）',
    }, null, 2);
  }

  const router = sessionRouter || (typeof mesh.getSessionRouter === 'function' ? mesh.getSessionRouter() : null) || globalThis.__sessionRouter || null;
  const coord = coordination || (typeof mesh.getCoordination === 'function' ? mesh.getCoordination() : null) || null;
  const isReadonly = typeof readonly === 'boolean' ? readonly : readonlyEnabled();
  const a = args && typeof args === 'object' ? args : {};

  if (toolName === 'soul_federation_peers') {
    const peers = mesh.listPeers();
    const out = {
      ok: true,
      readonly: true,
      total: peers.length,
      peers,
    };
    if (a.includeTopology === true) {
      out.topology = mesh.topology();
    }
    if (a.includeWorkspaces === true && router && typeof router.getHostWorkspaces === 'function') {
      out.workspaces = router.getHostWorkspaces();
    }
    return JSON.stringify(out, null, 2);
  }

  if (toolName === 'soul_federation_send') {
    const sendInput = {
      fromPeer: a.fromPeer || 'agent-soul',
      toPeer: a.toPeer,
      kind: a.kind || 'message',
      title: a.title,
      body: a.body,
      payload: a.payload,
      priority: a.priority || 'normal',
      correlationId: a.correlationId,
      hops: a.hops,
      maxHops: a.maxHops,
      routeTrace: a.routeTrace,
      workspace: a.workspace,
      projectId: a.projectId,
      workspaceId: a.workspaceId,
      sessionId: a.sessionId,
      autoHeal: a.autoHeal,
      deliverToSession: a.deliverToSession,
      ...(a.coordinationVersion !== undefined ? { coordinationVersion: a.coordinationVersion } : {}),
      ...(a.originInstanceId !== undefined ? { originInstanceId: a.originInstanceId } : {}),
      ...(a.targetInstanceId !== undefined ? { targetInstanceId: a.targetInstanceId } : {}),
      ...(a.targetChannel !== undefined ? { targetChannel: a.targetChannel } : {}),
      ...(a.execution !== undefined ? { execution: a.execution } : {}),
    };

    // Wave 7 硬分流：带 coordinationVersion 或执行意图时绝不降级走旧直投
    if (hasWave7CoordinationIntent(sendInput)) {
      if (isReadonly) {
        return JSON.stringify({
          ok: false,
          statusCode: 403,
          code: 'SOUL_READONLY',
          error: '只读模式下禁止提交 Wave 7 跨宿主协调作业',
        }, null, 2);
      }
      if (!coord || typeof coord.submitJob !== 'function') {
        return JSON.stringify({
          ok: false,
          statusCode: 503,
          code: 'COORDINATION_UNAVAILABLE',
          error: 'Wave 7 跨宿主协调引擎未初始化，拒绝降级走旧版投递',
        }, null, 2);
      }
      const res = await coord.submitJob(sendInput, {
        authenticatedHostInstanceId: (authContext && authContext.authenticatedHostInstanceId) || undefined,
        kernelEnvelope: (authContext && authContext.kernelEnvelope) || { stampedBy: 'kernel', adapter: 'mcp', spoofAttemptDetected: false },
        readonly: isReadonly,
      });
      return JSON.stringify(res, null, 2);
    }

    const res = await mesh.sendMessage(sendInput);
    return JSON.stringify(res, null, 2);
  }

  if (toolName === 'soul_federation_inbox') {
    const peer = String(a.peer || a.peerId || '').trim();
    if (!peer) {
      return JSON.stringify({ ok: false, code: 'INVALID_PEER', error: '缺少必填参数 peer' }, null, 2);
    }
    let ackResult = null;
    if (a.ackMessageId) {
      ackResult = mesh.ackMessage(peer, String(a.ackMessageId));
    }
    const inbox = mesh.readInbox(peer, {
      unreadOnly: a.unreadOnly !== false,
      limit: Number.isFinite(Number(a.limit)) ? Number(a.limit) : 20,
      markRead: a.markRead === true,
      kind: a.kind || null,
      includeWsDelivered: a.includeWsDelivered === true,
    });
    return JSON.stringify(ackResult ? { ...inbox, ack: ackResult } : inbox, null, 2);
  }

  if (toolName === 'soul_federation_reply') {
    const res = await mesh.replyMessage({
      messageId: a.messageId,
      fromPeer: a.fromPeer,
      body: a.body,
      title: a.title,
      status: a.status,
      result: a.result,
      payload: a.payload,
    });
    return JSON.stringify(res, null, 2);
  }

  return null;
}
