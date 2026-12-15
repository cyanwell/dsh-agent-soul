export default {
  id: 'sandbox-demo',
  name: '沙箱演示插件',
  version: '1.0.0',
  capabilities: ['tool', 'route', 'service'],
  async activate(ctx) {
    await ctx.registerTool({
      name: 'sb_echo',
      description: '回显输入文本',
      handler: (args = {}) => ({ echo: args.text }),
    });
    await ctx.registerTool({
      name: 'sb_async',
      description: '异步乘二',
      handler: async (args = {}) => ({ doubled: Number(args.n || 0) * 2 }),
    });
    await ctx.registerTool({
      name: 'sb_dirty',
      description: '返回包含函数的非纯 DTO',
      handler: () => ({ fn: () => {} }),
    });
    await ctx.registerRoute({
      method: 'GET',
      path: '/api/p/sb/status',
      handler: () => ({ ok: true, where: 'sandbox' }),
    });
    await ctx.registerService({
      name: 'sb-service',
      start: () => {},
      stop: () => {},
    });
  },
};
