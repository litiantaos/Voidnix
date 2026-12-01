import { registerMessages } from '@/runtime/i18n'

// 归档扩展文案
registerMessages({
  'archive.mode': { 'zh-CN': '模式', en: 'Mode' },
  'archive.selectedFiles': { 'zh-CN': '已选文件', en: 'Selected Files' },
  'archive.fileCount': { 'zh-CN': '{n}', en: '{n}' },
  'archive.removeFile': { 'zh-CN': '移除文件', en: 'Remove file' },
  'archive.group.common': { 'zh-CN': '通用', en: 'General' },
  'archive.group.params': { 'zh-CN': '参数', en: 'Parameters' },
  'archive.group.output': { 'zh-CN': '输出', en: 'Output' },
  'archive.group.filter': { 'zh-CN': '过滤', en: 'Filters' },
  'archive.group.advanced': { 'zh-CN': '高级', en: 'Advanced' },
  'archive.extract': { 'zh-CN': '解压', en: 'Extract' },
  'archive.extractNeedsArchive': {
    'zh-CN': '解压仅支持压缩包文件',
    en: 'Extraction accepts archive files only',
  },
  'archive.taskCounter': { 'zh-CN': '{i}/{n}', en: '{i}/{n}' },
  'archive.batchExtractDone': {
    'zh-CN': '已解压 {n} 个压缩包（共 {files} 个文件）',
    en: 'Extracted {n} archives ({files} files)',
  },
  'archive.batchExtractPartial': {
    'zh-CN': '已解压 {done}/{n} 个压缩包，{failed} 个失败（{error}）',
    en: 'Extracted {done}/{n} archives, {failed} failed ({error})',
  },
  'archive.truncated': {
    'zh-CN': '条目过多，仅显示前 {n} 项',
    en: 'Too many entries, showing first {n}',
  },
  'archive.entries': { 'zh-CN': '个条目', en: 'entries' },
  'archive.browseFiles': { 'zh-CN': '查看压缩包', en: 'Browse Archive' },
  'archive.truncatedShort': { 'zh-CN': '条目过多', en: 'Truncated' },
  // 处理态标题（任务名归已选清单面板，进度归「文件」行尾）
  'archive.extracting': { 'zh-CN': '正在解压', en: 'Extracting' },
  'archive.compress': { 'zh-CN': '压缩', en: 'Compress' },
  'archive.compressing': { 'zh-CN': '正在压缩', en: 'Compressing' },
  'archive.cancel': { 'zh-CN': '取消', en: 'Cancel' },
  'archive.cancelled': { 'zh-CN': '已取消', en: 'Cancelled' },
  'archive.extractDoneLabel': { 'zh-CN': '解压完成', en: 'Extracted' },
  'archive.compressDoneLabel': { 'zh-CN': '压缩完成', en: 'Compressed' },
  'archive.extractDone': { 'zh-CN': '已解压 {n} 个文件', en: 'Extracted {n} files' },
  'archive.compressDone': {
    'zh-CN': '已压缩 {n} 个文件（{size}）',
    en: 'Compressed {n} files ({size})',
  },
  'archive.junkSkipped': {
    'zh-CN': '已过滤 {n} 个条目',
    en: '{n} entries filtered',
  },
  'archive.skippedUnsafe': {
    'zh-CN': '已拦截 {n} 个危险路径条目',
    en: '{n} unsafe path entries blocked',
  },
  'archive.format': { 'zh-CN': '格式', en: 'Format' },
  'archive.level': { 'zh-CN': '压缩级别', en: 'Compression Level' },
  'archive.level.fastest': { 'zh-CN': '最快', en: 'Fastest' },
  'archive.level.standard': { 'zh-CN': '标准', en: 'Standard' },
  'archive.level.smallest': { 'zh-CN': '最小', en: 'Smallest' },
  'archive.password': { 'zh-CN': '密码', en: 'Password' },
  'archive.passwordHint': { 'zh-CN': 'AES-256 加密，留空不加密', en: 'AES-256, empty = none' },
  'archive.passwordSet': { 'zh-CN': '已设置', en: 'Set' },
  'archive.passwordUnset': { 'zh-CN': '未加密', en: 'Not Set' },
  'archive.passwordConfirm': { 'zh-CN': '确认密码', en: 'Confirm Password' },
  'archive.passwordMismatch': { 'zh-CN': '两次输入不一致', en: 'Passwords do not match' },
  'archive.passwordDialogHint': {
    'zh-CN': '两次输入一致后确定；均留空确定则清除密码',
    en: 'Enter twice to confirm; leave both empty to clear',
  },
  'archive.outputName': { 'zh-CN': '归档名称', en: 'Archive Name' },
  'archive.junkFilter': {
    'zh-CN': '过滤系统垃圾文件',
    en: 'Filter System Junk',
  },
  'archive.junkFilterHint': {
    'zh-CN': '.DS_Store、__MACOSX、._ 资源分叉等',
    en: '.DS_Store, __MACOSX, AppleDouble, etc.',
  },
  'archive.hiddenFilter': {
    'zh-CN': '过滤隐藏文件',
    en: 'Filter Hidden Files',
  },
  'archive.hiddenFilterHint': {
    'zh-CN': '点开头的文件/文件夹（含 .git 等）',
    en: 'Dot-prefixed files/folders (incl. .git)',
  },
})
