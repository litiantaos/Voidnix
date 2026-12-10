<template>
  <BaseListItem :icon-wrapper-class="iconWrapperClass">
    <template #icon>
      <ResultIcon :item="item" :extension-icon="extension?.meta.icon" />
    </template>
    <template #title>
      <!-- 标题走 slot 路径（BaseListItem 不再代截断）：单行标题在此自加 block truncate -->
      <span class="block truncate" :class="{ 'text-accent': item.data?.isHighlight }">{{
        item.title
      }}</span>
    </template>
    <template #subtitle>
      <!-- file/folder：父目录分段（head 截断 + tail 不换行），优先于 description（description=path 同时供 fuzzy 评分） -->
      <template v-if="filePathInfo">
        <span class="flex-[0_1_auto] min-w-0 truncate" :title="filePathInfo.parent">
          {{ filePathInfo.parts.head }}
        </span>
        <span flex="none" whitespace="nowrap">
          {{ filePathInfo.parts.tail }}
        </span>
      </template>
      <!-- 副标题小字承载错误语义色（标题/图标保持行常规色） -->
      <span
        v-else-if="item.description"
        class="flex-1 min-w-0 truncate"
        :class="{ 'text-danger': item.data?.tone === 'danger' }"
      >
        {{ item.description }}
      </span>
    </template>
    <template #trailing>
      <span v-if="item.source" text="xs muted" whitespace="nowrap">{{ item.source }}</span>
    </template>
  </BaseListItem>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import BaseListItem from '@/components/ui/BaseListItem.vue'
import ResultIcon from '@/components/layout/ResultIcon.vue'
import { getParentPath, formatPathParts } from '@/utils/format'
import { isImageIcon } from '@/utils/icons'
import type { Extension, SearchResult } from '@/runtime/types'

const props = defineProps<{
  item: SearchResult
  extension?: Extension | null
}>()

const isFileOrFolder = computed(
  () => props.item.data?.kind === 'file' || props.item.data?.kind === 'folder',
)

/** file/folder 父目录分段：computed 避免模板内 3 次重复调用 */
const filePathInfo = computed(() => {
  if (!isFileOrFolder.value || !props.item.data?.path) return null
  const parent = getParentPath(props.item.data.path)
  return { parent, parts: formatPathParts(parent) }
})

/** 图标 wrapper 背景：图片图标透明底自显；其余默认 fill-mist 冷雾衬底 */
const iconWrapperClass = computed(() => {
  const effective = props.item.icon || (props.item.data?.icon as string | undefined)
  if (isImageIcon(effective)) return 'bg-transparent'
  return undefined
})
</script>
