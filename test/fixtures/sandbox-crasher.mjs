export default {
  id: 'sandbox-crasher',
  name: '沙箱崩溃演示插件',
  version: '1.0.0',
  capabilities: ['tool'],
  async activate(ctx) {
    await ctx.registerTool({
      name: 'crash_now',
      description: '模拟插件崩溃退出',
      handler: () => {
        process.exit(1);
      },
    });
  },
};
