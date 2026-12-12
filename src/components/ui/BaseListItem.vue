<template>
  <div ref="rootRef">
    <!-- 行高过渡壳（useHeightTransition）：壳在内容高度变化时显式驱动 height 过渡
         （下方行随流平滑位移），measure 层承载原有全部布局并保持自然高度供 RO 观察
         ——观察壳自身会读到动画中间值，retarget 追逐自身不收敛 -->
    <div ref="measureRef" flex p="3" gap="3" text="primary" class="items-start">
      <!-- 图标井经 list-icon-well 令牌定 42 方（行高基准：单行标题与两行栈均以此定高，
           图标列跨行一致；尺寸独立于文字尺度，改字号不联动）。
           根恒顶对齐：行高超过井的多行标题行，图标保持与首行文字平齐（居中会让图标
           悬浮在文字中段）；单行行井即行高，顶/居中无差异——文字栈的垂直居中由
           标题列 self-stretch + justify-center 单一承担，不再按 slot/prop 推断根对齐 -->
      <div
        v-if="icon || $slots.icon"
        class="radius-ctrl flex-center list-icon-well"
        :class="iconWrapperClass || 'fill-mist'"
        shrink="0"
        overflow="hidden"
      >
        <slot name="icon">
          <img
            v-if="isImageIcon(icon)"
            :src="iconImageSrc(icon)"
            h="[57%]"
            max-w="[57%]"
            w="[57%]"
            object="contain"
            alt=""
          />
          <i v-else-if="icon" :class="icon" text="sm"></i>
        </slot>
      </div>
      <!-- 标题列占满剩余宽度，行尾控件按自身尺寸靠右收放。
           self-stretch 撑满行高 + justify-center 居中文字栈：列矮于行（无副标题行行高
           由 42px 井决定）时内容垂直居中——列不拉伸则 justify-center 永不生效，无副标题
           行的标题钉在井行顶部（靠上错位的根因）；多行标题列即行高，stretch 空转、
           图标随根顶对齐保持顶部。
           title slot 优先于 title prop（截断语义）：slot 内容自管换行/截断，prop 单行截断 -->
      <div class="flex flex-1 flex-col self-stretch" min-w="0" justify="center" gap="1">
        <div text="sm" font="medium" :class="[titleClass, { truncate: !hasSlot('title') }]">
          <slot name="title">{{ title }}</slot>
        </div>
        <!-- 副标题槽契约：flex 行（见下方包装层），消费方在此排分段值/行内操作，
             溢出由包装层 overflow-hidden 裁切，单值文本须自加 truncate -->
        <div
          v-if="hasSlot('subtitle')"
          text="xs muted"
          flex
          w="full"
          items="center"
          overflow="hidden"
        >
          <slot name="subtitle">
            <span class="flex-1 min-w-0 truncate" :title="subtitleTitle">{{ subtitle }}</span>
          </slot>
        </div>
      </div>
      <div v-if="hasSlot('trailing')" class="flex-none self-center">
        <slot name="trailing" />
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, useSlots, Comment } from 'vue'
import { isImageIcon, iconImageSrc } from '@/utils/icons'
import { useHeightTransition } from '@/composables/useHeightTransition'

const props = defineProps<{
  title?: string
  subtitle?: string
  /** 副标题截断时的悬停全文（后端错误等长文案；无则不挂 title） */
  subtitleTitle?: string
  /** 字体图标类（`i-` 前缀）或图片图标（裸 base64 / data URI）：形态判定与拼装归 utils/icons，
   *  本组件只负责呈现尺寸（图片 57% 居中于井内）。富图标走 #icon slot（如 ResultIcon） */
  icon?: string
  /** 图标井背景覆盖：默认 fill-mist；slot 满幅呈现图片（如 ResultItem）时由消费方关底 */
  iconWrapperClass?: string
  /** 标题色调：accent（强调，如代理当前节点）/ danger（危险操作，如移除） */
  tone?: 'accent' | 'danger'
}>()

const slots = useSlots()

// ─── 行高过渡 ───────────────────────────────────────────────

const rootRef = ref<HTMLElement | null>(null)
const measureRef = ref<HTMLElement | null>(null)
useHeightTransition(rootRef, measureRef)

/** 标题语义色：tone 驱动，元素自身声明优先于 .ui-active 继承色 */
const titleClass = computed(() => {
  if (props.tone === 'accent') return 'text-accent'
  if (props.tone === 'danger') return 'text-danger'
  return undefined
})

/** 槽位（title/subtitle/trailing）是否实际有内容：prop 或 slot 渲染出非注释节点。
 *  空 slot（条件全 false）返回注释节点数组，v-if 据此跳过整行/切换布局模式。
 *  不用 computed：slot 集合形态由父 render 驱动（动态 slot 经 DYNAMIC_SLOTS force
 *  update 同步到本组件），不在响应式系统内——slot 缺席分支的依赖集为空，false 会被
 *  永久缓存，父组件再度传入 slot 也不失效（brew 更新按钮运行态清空后不恢复的根因） */
function hasSlot(name: 'title' | 'subtitle' | 'trailing'): boolean {
  if (name === 'subtitle' && props.subtitle) return true
  const v = slots[name]?.()
  return !!v && v.some((n) => n.type !== Comment)
}
</script>
