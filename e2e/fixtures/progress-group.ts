// e2e 夹具：进度组几何——行尾（inline）与紧凑（compact）两形态，数字出现前后组宽 / 条宽 /
// 槽位起点必须不变。组件本体在 src（Uno 扫描覆盖）；本文件不依赖 Uno 类，行容器用内联样式，
// 避免测试类进产物。
import { createApp, defineComponent, h } from 'vue'
import 'virtual:uno.css'
import '@/styles/theme.css'
import BaseProgressGroup from '@/components/ui/BaseProgressGroup.vue'

const Row = (tag: string, percent: number | null, layout: 'inline' | 'compact' = 'inline') =>
  h(
    'div',
    {
      style:
        'display:flex;align-items:center;gap:12px;padding:0 16px;height:48px;font:13px system-ui',
    },
    [
      h('span', { style: 'flex:1;min-width:0;overflow:hidden;white-space:nowrap' }, tag),
      h('div', { 'data-group': tag, style: 'flex:none' }, [
        h(BaseProgressGroup, { value: percent, percent, layout }),
      ]),
    ],
  )

createApp(
  defineComponent({
    setup() {
      return () =>
        h('div', null, [
          Row('marquee', null),
          Row('percent', 45),
          Row('compact-marquee', null, 'compact'),
          Row('compact-percent', 42, 'compact'),
        ])
    },
  }),
).mount('#app')
