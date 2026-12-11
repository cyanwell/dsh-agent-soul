// HPA npm adapter test fixture: counts Chinese characters and English words.
export default {
  id: 'hpa-test-word-counter',
  name: 'Word Counter Fixture',
  version: '1.2.3',
  capabilities: ['tool'],
  async activate(ctx) {
    await ctx.registerTool({
      name: 'npm_word_count',
      description: '统计文本中的中文字数与英文单词数',
      handler: (args = {}) => {
        const text = String((args && args.text) || '');
        const chinese = (text.match(/[\u4e00-\u9fff]/g) || []).length;
        const english = (text.match(/[A-Za-z]+/g) || []).length;
        return { chinese, english };
      },
    });
  },
};
