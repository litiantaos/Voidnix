<template>
  <BaseDialog
    :title="t('settings.checkUpdate')"
    :ok-label="okLabel"
    :cancel-label="cancelLabel"
    :show-cancel="showCancel"
    :close-on-confirm="closesOnConfirm"
    :confirm-disabled="updateStore.downloading || installing"
    :confirm-loading="installing"
    size="sm"
    @confirm="onConfirm"
    @cancel="emit('close')"
  >
    <div flex="~ col" gap="3">
      <!-- 检查中：文案 + 不定进度条（统一 BaseProgress，无分母不伪造百分比） -->
      <div v-if="updateStore.checking" flex="~ col" gap="1.5">
        <div text="xs secondary">{{ t('updateDialog.checking') }}</div>
        <BaseProgress :value="null" />
      </div>

      <!-- 检查完成：发现新版本 / 已是最新版本，失败提示统一落内容底部 -->
      <template v-else>
        <!-- 发现新版本 -->
        <template v-if="updateStore.info">
          <div text="xs secondary" flex gap="2" items="center">
            <span>{{ t('updateDialog.newVersionFound') }}</span>
            <span font="mono">v{{ updateStore.info.currentVersion }}</span>
            <span class="i-ri-arrow-right-line" text="muted"></span>
            <span text="accent" font="medium mono">v{{ updateStore.info.newVersion }}</span>
          </div>

          <p v-if="updateStore.info.body" text="xs secondary" leading="relaxed" line-clamp="4">
            {{ updateStore.info.body }}
          </p>

          <!-- 下载进度：两端对齐形态——条吃满整行，说明行在条下方（左：已下载/总量大小，
               右：百分比）；数据未到时该行不渲染（不留空行），弹窗高度由内容动画吸收 -->
          <BaseProgressGroup
            v-if="updateStore.downloading || updateStore.downloaded"
            :value="pct"
            :percent="pct"
            :label="sizeLabel"
            layout="stacked"
            text-class="text-xs text-muted font-mono"
          />
        </template>

        <p v-else-if="!updateStore.error" text="xs secondary">
          {{
            updateStore.currentVersion
              ? t('settings.upToDate', { version: updateStore.currentVersion })
              : t('updateDialog.upToDate')
          }}
        </p>

        <!-- 失败：本地化说明 + 未知错误的原始详情，统一错误提示块（长 URL 可任意断行） -->
        <BaseErrorNotice v-if="updateStore.error" :message="errorSummary" :detail="errorDetail" />
      </template>
    </div>
  </BaseDialog>
</template>

<script setup lang="ts">
import { ref, computed } from 'vue'
import { relaunch } from '@tauri-apps/plugin-process'
import BaseDialog from './BaseDialog.vue'
import BaseErrorNotice from './BaseErrorNotice.vue'
import BaseProgress from './BaseProgress.vue'
import BaseProgressGroup from './BaseProgressGroup.vue'
import { t } from '@/runtime/i18n'
import { useUpdateStore } from '@/stores/update'
import { formatBytes, formatBytesPair } from '@/utils/format'
import { classifyUpdateError } from '@/utils/update-error'

const emit = defineEmits<{ close: [] }>()

const updateStore = useUpdateStore()
const installing = ref(false)

/** 下载百分比；已完成恒 100%（不依赖 Finished 事件与 promise 的先后）；
 *  0 = 尚未回报分母（下载刚起步），传 null 让进度条走不定进度、不伪造 0% */
const pct = computed<number | null>(() => {
  if (updateStore.downloaded) return 100
  const v = Math.round((updateStore.progress ?? 0) * 100)
  return v > 0 ? v : null
})

/** 说明行左侧：已下载 / 总量；总量未知（服务端无 content-length）时只显示已下载量
 *  （与视频 / 代理核心下载的按钮回退同口径） */
const sizeLabel = computed(() => {
  const { downloadedBytes, totalBytes } = updateStore
  if (totalBytes > 0) return formatBytesPair(downloadedBytes, totalBytes)
  return downloadedBytes > 0 ? formatBytes(downloadedBytes) : ''
})

const hasUpdate = computed(() => !!updateStore.info)
const failed = computed(() => !updateStore.info && !!updateStore.error)

const errorInfo = computed(() =>
  updateStore.error ? classifyUpdateError(updateStore.error) : null,
)

/** 失败说明：已知类型给用户可行动的一句话；状态码随服务器错误透出。 */
const errorSummary = computed(() => {
  const info = errorInfo.value
  if (!info) return ''
  if (info.kind === 'network') return t('updateDialog.errorNetwork')
  if (info.kind === 'server') {
    return info.status
      ? t('updateDialog.errorServerStatus', { status: info.status })
      : t('updateDialog.errorServer')
  }
  return t('updateDialog.errorUnknown')
})

/** 原始错误详情：仅未知类型展示（已知类型已由说明覆盖，原文是开发者向英文串）。 */
const errorDetail = computed(() => (errorInfo.value?.kind === 'unknown' ? updateStore.error : null))

const okLabel = computed(() => {
  if (updateStore.checking) return t('common.cancel')
  if (failed.value) return t('updateDialog.retry')
  if (!updateStore.info) return t('settings.updateOK')
  if (updateStore.downloading) return t('settings.downloading')
  if (updateStore.downloaded)
    return installing.value ? t('updateDialog.installing') : t('updateDialog.installNow')
  return t('settings.downloadAndInstall')
})

const cancelLabel = computed(() => (failed.value ? t('common.cancel') : t('updateDialog.later')))

// 双按钮仅在「有更新（稍后）/ 失败（取消）」形态；检查中（取消）/ 无更新（好的）单按钮
const showCancel = computed(() => hasUpdate.value || failed.value)

// 确认即关窗：检查中取消、无更新好的；重试与下载/安装由 confirm handler 自管（弹窗保持）
const closesOnConfirm = computed(() => updateStore.checking || (!updateStore.info && !failed.value))

async function onConfirm() {
  if (updateStore.checking) {
    // 关窗不打断检查：结果后台落地（发现更新时搜索栏角标出现）
    updateStore.closeDialog()
    return
  }
  if (!updateStore.info) {
    if (failed.value) {
      updateStore.startCheck()
      return
    }
    updateStore.closeDialog()
    return
  }
  if (updateStore.downloaded) {
    installing.value = true
    try {
      await updateStore.install()
      await relaunch()
    } catch {
      installing.value = false
    }
  } else if (!updateStore.downloading) {
    await updateStore.download()
  }
}
</script>
