import { registerMessages } from '@/runtime/i18n'

// 图片处理扩展文案
registerMessages({
  'image.removeBg': { 'zh-CN': '移除背景', en: 'Remove Background' },
  'image.stitch': { 'zh-CN': '拼接长图', en: 'Stitch Images' },

  // 预览区
  'image.original': { 'zh-CN': '原图', en: 'Original' },
  'image.result': { 'zh-CN': '处理结果', en: 'Result' },

  // 按钮
  'image.select': { 'zh-CN': '选择', en: 'Select' },
  'image.add': { 'zh-CN': '添加', en: 'Add' },
  'image.sameDir': { 'zh-CN': '同目录', en: 'Same Folder' },
  'image.copy': { 'zh-CN': '复制', en: 'Copy' },
  'image.save': { 'zh-CN': '保存', en: 'Save' },

  // 输入 / 已选图片面板
  'image.imageFile': { 'zh-CN': '图片文件', en: 'Image File' },
  'image.selectedImages': { 'zh-CN': '已选图片', en: 'Selected Images' },
  'image.fileCount': { 'zh-CN': '{n}', en: '{n}' },
  'image.removeImage': { 'zh-CN': '移除图片', en: 'Remove image' },
  'image.setCurrent': { 'zh-CN': '设为当前图片', en: 'Set as current image' },
  'image.moveUp': { 'zh-CN': '上移', en: 'Move Up' },
  'image.moveDown': { 'zh-CN': '下移', en: 'Move Down' },
  'image.engineStatus': {
    'zh-CN': '移除背景引擎：{engine}',
    en: 'Background engine: {engine}',
  },
  'image.briaTokenMissing': {
    'zh-CN': '使用前需配置 Bria API Token',
    en: 'Configure a Bria API token first',
  },

  // 拼接参数
  'image.width': { 'zh-CN': '宽度', en: 'Width' },
  'image.height': { 'zh-CN': '高度', en: 'Height' },
  'image.segmentingForeground': { 'zh-CN': '正在抠图…', en: 'Removing background…' },
  'image.stitching': { 'zh-CN': '正在拼接…', en: 'Stitching…' },
  'image.mode': { 'zh-CN': '模式', en: 'Mode' },
  'image.group.common': { 'zh-CN': '通用', en: 'General' },
  'image.direction': { 'zh-CN': '方向', en: 'Direction' },
  'image.direction.vertical': { 'zh-CN': '纵向', en: 'Vertical' },
  'image.direction.horizontal': { 'zh-CN': '横向', en: 'Horizontal' },
  'image.group.params': { 'zh-CN': '参数', en: 'Parameters' },
  'image.gap': { 'zh-CN': '间距', en: 'Gap' },

  // 输出
  'image.outputDir': { 'zh-CN': '输出目录', en: 'Output Folder' },
  'image.sameAsSource': { 'zh-CN': '与源文件相同', en: 'Same as source' },
  'image.group.output': { 'zh-CN': '输出', en: 'Output' },

  // 处理态（面板标题 + 图片文件行尾进度，见 docs/design.md「处理态」）
  'image.taskRemoveBg': { 'zh-CN': '正在移除背景', en: 'Removing background' },
  'image.taskStitch': { 'zh-CN': '正在拼接长图', en: 'Stitching images' },
  'image.taskDone': { 'zh-CN': '处理完成', en: 'Completed' },
  'image.taskCounter': { 'zh-CN': '{i}/{n}', en: '{i}/{n}' },
  'image.processed': { 'zh-CN': '已处理', en: 'Processed' },
  'image.previewFailed': { 'zh-CN': '无法预览', en: 'Preview unavailable' },
  'image.engineChanged': {
    'zh-CN': '处理期间引擎已变更，结果已作废',
    en: 'Engine changed during processing; results discarded',
  },

  // 状态
  'image.cannotReadImage': { 'zh-CN': '无法读取图片', en: 'Cannot read image' },
  'image.processFailed': { 'zh-CN': '处理失败', en: 'Processing failed' },
  'image.stitchFailed': { 'zh-CN': '拼接失败', en: 'Stitching failed' },
  'image.copyFailed': { 'zh-CN': '复制失败', en: 'Copy failed' },
  'image.saveFailed': { 'zh-CN': '保存失败', en: 'Save failed' },
  'image.copiedToClipboard': { 'zh-CN': '已复制到剪贴板', en: 'Copied to clipboard' },
  'image.saved': { 'zh-CN': '已保存', en: 'Saved' },
  'image.savedAll': { 'zh-CN': '已保存 {n} 张', en: 'Saved {n} images' },
  'image.savedPartial': {
    'zh-CN': '已保存 {saved} 张，{failed} 张失败',
    en: '{saved} saved, {failed} failed',
  },
  'image.batchDone': { 'zh-CN': '已完成 {n} 张', en: 'Processed {n} images' },
  'image.batchDonePartial': {
    'zh-CN': '完成 {done}/{n}，{failed} 张失败',
    en: '{done}/{n} done, {failed} failed',
  },

  // 设置：移除背景引擎
  'image.settings': { 'zh-CN': '设置', en: 'Settings' },
  'image.closeSettings': { 'zh-CN': '关闭设置', en: 'Close Settings' },
  'image.group.removeBg': { 'zh-CN': '移除背景', en: 'Background Removal' },
  'image.engine': { 'zh-CN': '引擎', en: 'Engine' },
  'image.engineHint': {
    'zh-CN': '系统模型本地免费；云端模型毛发与复杂边缘更准（图片会上传 Bria）',
    en: 'Local model is free; cloud model handles hair and complex edges better (uploads to Bria)',
  },
  'image.engine.vision': { 'zh-CN': '系统 Vision（本地）', en: 'System Vision (local)' },
  'image.engine.bria': { 'zh-CN': 'Bria RMBG-2.0（云端）', en: 'Bria RMBG-2.0 (cloud)' },
  'image.cloudMaxEdge': { 'zh-CN': '云端最长边', en: 'Cloud Max Edge' },
  'image.cloudMaxEdgeHint': {
    'zh-CN': '越小上传/下载越快；2048 对一般抠图足够，要原图选「原始」',
    en: 'Smaller is faster; 2048 is enough for most cutouts, choose Original for full resolution',
  },
  'image.cloudMaxEdge.original': { 'zh-CN': '原始', en: 'Original' },
  'image.preparing': { 'zh-CN': '准备图片…', en: 'Preparing image…' },
  'image.uploading': { 'zh-CN': '上传并处理中…', en: 'Uploading and processing…' },
  'image.downloading': { 'zh-CN': '下载结果…', en: 'Downloading result…' },
  'image.briaToken': { 'zh-CN': 'Bria API Token', en: 'Bria API Token' },
  'image.briaTokenHint': {
    'zh-CN': '明文保存在本地扩展配置',
    en: 'Stored in plain text in local extension config',
  },
  'image.briaTokenPlaceholder': { 'zh-CN': '粘贴 Token', en: 'Paste token' },
  'image.briaTokenRequired': {
    'zh-CN': '未配置 Bria API Token，请先在设置中填写',
    en: 'Bria API Token is not configured. Add it in Settings.',
  },
  'image.briaConsole': { 'zh-CN': 'Bria 控制台', en: 'Bria Console' },
  'image.briaFreeHint': {
    'zh-CN': '新账户 100 次免费，之后约 $0.018/张',
    en: '100 free calls for new accounts, then about $0.018/image',
  },
  'image.open': { 'zh-CN': '打开', en: 'Open' },
})
