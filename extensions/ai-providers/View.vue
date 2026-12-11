<template>
  <div class="flex-col-view">
    <BaseSetupState
      v-if="keyRows.length === 0"
      :title="t('ai-providers.empty')"
      :action-text="t('ai-providers.addProvider')"
      @configure="openCreateProvider"
    />

    <BaseList
      v-else
      :items="rows"
      v-model:selected-index="selectedIndex"
      group-field="group"
      :group-title="groupTitle"
      :keyboard-active="!panelOpen && !showProviderModal && !showKeyModal"
      @execute="onExecute"
      @contextmenu="toggleOpen"
    >
      <template #group-title="{ group }">
        <span class="flex-1 min-w-0 truncate">{{ groupTitle(group) }}</span>
        <BaseButton
          icon="i-ri-settings-3-line"
          :title="t('ai-providers.editProvider')"
          @click.stop="openEditProvider(group)"
        />
        <BaseButton
          icon="i-ri-add-line"
          :title="t('ai-providers.addKey')"
          @click.stop="openCreateKey(group)"
        />
      </template>

      <template #item="{ item }">
        <BaseListItem>
          <template #title>
            <div flex gap="2" items="center" min-w="0">
              <span truncate>{{ item.slot.label || 'Key' }}</span>
              <span v-if="planTag(item)" class="plan-tag">{{ planTag(item) }}</span>
              <span v-if="item.usage.kind === 'zhipu' && item.usage.expired" class="status-tag">
                {{ t('ai-providers.expired') }}
              </span>
            </div>
          </template>

          <template #subtitle>
            <!-- Key 归副标题（与改版前一致）：标题行只留备注与档位/状态标签。
                 卡面板形态（智谱及其加载/错误）：key 单独成行置顶，下方卡面板/占位；
                 行内形态（DeepSeek / 无用量 / 其加载与错误）：BaseMeta 单行，key 以 muted 段领起 -->
            <div
              v-if="
                item.usage.kind === 'zhipu' ||
                ((item.usage.kind === 'loading' || item.usage.kind === 'error') && item.usage.cards)
              "
              class="usage-stack"
            >
              <span class="usage-key" truncate>{{ item.usage.masked }}</span>
              <!-- 智谱：卡片式配额面板（参考 quota dashboard）——标签在左、大数值在右、
                   下方进度条、右下角紧凑重置倒计时；30d 独立成卡带曲线。网格列数随实际卡数
                   收缩，窗口缺失不留空洞；数据全空则仅 key 行 -->
              <div
                v-if="item.usage.kind === 'zhipu' && hasZhipuUsage(item.usage.view)"
                class="usage-cards"
                :style="usageGridStyle(item.usage.view)"
              >
                <div
                  v-for="w in item.usage.view.windows"
                  :key="w.label"
                  class="usage-card"
                  :title="windowHint(w)"
                >
                  <div class="usage-card-head">
                    <span class="usage-card-label">{{ w.label }}</span>
                    <span class="usage-card-value" :class="TONE_CLASS[w.tone]">
                      <span class="usage-num">{{ w.percent }}</span>
                      <span class="usage-unit">%</span>
                    </span>
                  </div>
                  <div class="usage-card-bar">
                    <BaseProgress size="md" :value="w.percent" :tone="w.tone" />
                  </div>
                  <span v-if="w.resetAt" class="usage-card-caption">
                    <i class="i-ri-time-line" />
                    {{ w.remain }}
                  </span>
                </div>

                <div
                  v-if="has30d(item.usage.view)"
                  class="usage-card usage-card-30d"
                  :title="totalHint(item.usage.view)"
                >
                  <div class="usage-card-head">
                    <span class="usage-card-label">30d</span>
                    <span class="usage-card-value">
                      <span class="usage-num">{{ usage30dNum(item.usage.view) }}</span>
                      <span v-if="usage30dUnit(item.usage.view)" class="usage-unit usage-unit-word">
                        {{ usage30dUnit(item.usage.view) }}
                      </span>
                    </span>
                  </div>
                  <span
                    v-if="item.usage.view.series.length > 1"
                    class="usage-card-chart"
                    :title="chartHint(item.usage.view)"
                  >
                    <SparkLine :data="item.usage.view.series" :height="26" />
                  </span>
                </div>
              </div>

              <div
                v-else-if="item.usage.kind === 'loading'"
                class="usage-placeholder usage-placeholder-tall"
              >
                <span class="usage-state">
                  <i class="i-ri-loader-4-line animate-spin" />
                  <span>{{ t('ai-providers.loadingUsage') }}</span>
                </span>
              </div>

              <div
                v-else-if="item.usage.kind === 'error'"
                class="usage-placeholder usage-placeholder-tall usage-placeholder-error"
              >
                <span class="usage-state usage-error" :title="item.usage.error">
                  <i class="i-ri-error-warning-line" />
                  <span class="usage-error-text">{{ item.usage.error }}</span>
                </span>
              </div>
            </div>

            <!-- 行内形态：DeepSeek 余额（官方 API 仅 /user/balance 一个计费端点，单值不做卡面板）
                 / 无用量 Key 行 / 行内加载与错误。余额金额 primary，余额不足 danger 段，
                 充值/赠送拆分与多币种全量在 tooltip -->
            <BaseMeta
              v-else
              class="w-full"
              :title="item.usage.kind === 'deepseek' ? balanceTooltip(item.usage.view) : undefined"
            >
              <span class="usage-key" truncate>{{ item.usage.masked }}</span>
              <template v-if="item.usage.kind === 'deepseek'">
                <span v-if="!item.usage.view.isAvailable" class="usage-balance-status">
                  {{ t('ai-providers.insufficientBalance') }}
                </span>
                <span
                  v-for="b in item.usage.view.balances"
                  :key="b.currency"
                  class="usage-balance-main"
                >
                  <span class="usage-balance-symbol">{{ b.symbol }}</span>{{ b.amount }}
                </span>
                <span
                  v-if="item.usage.view.balances.length === 0 && item.usage.view.isAvailable"
                  class="usage-balance-ok"
                >
                  {{ t('ai-providers.available') }}
                </span>
              </template>
              <span v-else-if="item.usage.kind === 'loading'" class="usage-state">
                <i class="i-ri-loader-4-line animate-spin" />
                <span>{{ t('ai-providers.loadingUsage') }}</span>
              </span>
              <span
                v-else-if="item.usage.kind === 'error'"
                class="usage-state usage-error"
                :title="item.usage.error"
              >
                <i class="i-ri-error-warning-line" />
                <span class="usage-error-text">{{ item.usage.error }}</span>
              </span>
            </BaseMeta>
          </template>
        </BaseListItem>
      </template>
    </BaseList>

    <!-- Cmd+Enter 动作面板（粘贴 / 删除） -->
    <Teleport to="body">
      <Transition name="ui-popup" appear>
        <div
          v-if="panelOpen"
          ref="panelRef"
          tabindex="-1"
          class="dropdown-panel outline-none bottom-3 right-3 fixed z-50"
          role="menu"
        >
          <BaseDropdownItems
            :items="actionMenuItems"
            :active-index="menuIndex"
            @select="onMenuClick"
            @hover="(i: number) => (menuIndex = i)"
          />
        </div>
      </Transition>
    </Teleport>

    <!-- 提供商：URL + 模型（创建时带首把 Key） -->
    <BaseDialog
      v-if="showProviderModal"
      :title="
        providerModalMode === 'create'
          ? t('ai-providers.addProvider')
          : t('ai-providers.editProvider')
      "
      variant="form"
      size="md"
      show-footer
      :ok-label="t('common.save')"
      @confirm="saveProvider"
      @cancel="showProviderModal = false"
    >
      <div flex="~ col" gap="3">
        <div class="form-field">
          <span class="form-label">{{ t('ai-providers.name') }}</span>
          <BaseInput v-model="providerForm.name" :placeholder="nameFieldPlaceholder" />
        </div>

        <div class="form-field">
          <span class="form-label">OpenAI Chat URL</span>
          <BaseInput v-model="providerForm.chatEndpoint" :placeholder="EXAMPLE_ENDPOINT" />
        </div>

        <div class="form-field">
          <span class="form-label">OpenAI Responses URL</span>
          <BaseInput
            v-model="providerForm.responsesEndpoint"
            :placeholder="EXAMPLE_RESPONSES_ENDPOINT"
          />
        </div>

        <div class="form-field">
          <span class="form-label">Anthropic Messages URL</span>
          <BaseInput
            v-model="providerForm.anthropicEndpoint"
            :placeholder="EXAMPLE_ANTHROPIC_ENDPOINT"
          />
        </div>

        <div class="form-field">
          <span class="form-label">{{ t('ai-providers.modelId') }}</span>
          <div flex="~ col" gap="1.5">
            <div v-for="(_, i) in providerForm.models" :key="i" flex gap="1.5" items="center">
              <BaseInput
                v-model="providerForm.models[i]"
                :placeholder="t('ai-providers.modelId')"
                class="flex-1"
              />
              <BaseButton
                v-if="i > 0"
                class="text-danger"
                icon="i-ri-close-line"
                :title="t('common.delete')"
                @click="providerForm.models.splice(i, 1)"
              />
              <BaseButton
                v-else
                icon="i-ri-add-line"
                :title="t('common.add')"
                @click="providerForm.models.push('')"
              />
            </div>
          </div>
        </div>

        <template v-if="providerModalMode === 'create'">
          <div class="form-field">
            <span class="form-label">{{ t('ai-providers.label') }}</span>
            <BaseInput
              v-model="providerForm.firstKeyLabel"
              :placeholder="t('ai-providers.labelPlaceholder')"
            />
          </div>
          <div class="form-field">
            <span class="form-label">API Key</span>
            <BaseInput
              v-model="providerForm.firstKey"
              :type="createKeyVisible ? 'text' : 'password'"
              placeholder="sk-..."
            >
              <template #suffix>
                <BaseButton
                  variant="ghost"
                  :icon="createKeyVisible ? 'i-ri-eye-off-line' : 'i-ri-eye-line'"
                  size="inline"
                  @click.stop="createKeyVisible = !createKeyVisible"
                />
              </template>
            </BaseInput>
          </div>
        </template>
      </div>

      <template #footer-start>
        <BaseButton
          v-if="providerModalMode === 'edit' && editingProviderId"
          variant="danger"
          @click="removeProviderAndClose"
        >
          {{ t('common.delete') }}
        </BaseButton>
      </template>
    </BaseDialog>

    <!-- 单把 Key 编辑 -->
    <BaseDialog
      v-if="showKeyModal"
      :title="keyModalMode === 'create' ? t('ai-providers.addKey') : t('ai-providers.editKey')"
      variant="form"
      size="sm"
      show-footer
      :ok-label="t('common.save')"
      @confirm="saveKey"
      @cancel="showKeyModal = false"
    >
      <div flex="~ col" gap="3">
        <div class="form-field">
          <span class="form-label">{{ t('ai-providers.label') }}</span>
          <BaseInput v-model="keyForm.label" :placeholder="t('ai-providers.labelPlaceholder')" />
        </div>
        <div class="form-field">
          <span class="form-label">API Key</span>
          <BaseInput
            v-model="keyForm.apiKey"
            :type="keyEditVisible ? 'text' : 'password'"
            placeholder="sk-..."
          >
            <template #suffix>
              <BaseButton
                variant="ghost"
                :icon="keyEditVisible ? 'i-ri-eye-off-line' : 'i-ri-eye-line'"
                size="inline"
                @click.stop="keyEditVisible = !keyEditVisible"
              />
            </template>
          </BaseInput>
        </div>
      </div>

      <template #footer-start>
        <BaseButton
          v-if="keyModalMode === 'edit' && canDeleteKey"
          variant="danger"
          @click="removeKeyAndClose"
        >
          {{ t('common.delete') }}
        </BaseButton>
      </template>
    </BaseDialog>
  </div>
</template>

<script setup lang="ts">
import {
  ref,
  computed,
  reactive,
  watch,
  onMounted,
  onUnmounted,
  onActivated,
  onDeactivated,
  type Ref,
} from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useAppStore } from '@/stores/app'
import { showToast } from '@/composables/useToast'
import { useActionPanel } from '@/composables/useActionPanel'
import { t } from '@/runtime/i18n'
import { CMD } from '@/commands'
import {
  config,
  type AiKeySlot,
  addAiProvider,
  removeAiProvider,
  updateAiProvider,
  pasteOut,
  resolveUsageKind,
  newKeySlot,
  addKeyToProvider,
  removeKeyFromProvider,
  getProviderById,
  providerDisplayName,
} from '@/runtime/ai-providers'
import { providerLabelFromUrl, toErrorMessage } from '@/utils/format'
import {
  maskKey,
  normalizeZhipuMonitor,
  normalizeDeepseekBalance,
  buildZhipuUsage,
  buildDeepseekUsage,
  formatCompactCount,
  type DeepseekUsage,
  type KeyMonitor,
  type UsageMeterTone,
  type UsageWindow,
  type ZhipuUsage,
} from './logic'
import { createProviderTick } from './bridge'
import BaseList from '@/components/ui/BaseList.vue'
import BaseListItem from '@/components/ui/BaseListItem.vue'
import BaseSetupState from '@/components/ui/BaseSetupState.vue'
import BaseDialog from '@/components/ui/BaseDialog.vue'
import BaseInput from '@/components/ui/BaseInput.vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseProgress from '@/components/ui/BaseProgress.vue'
import BaseMeta from '@/components/ui/BaseMeta.vue'
import BaseDropdownItems, { type PanelItem } from '@/components/ui/BaseDropdownItems.vue'
import SparkLine from './SparkLine.vue'

// ─── 行模型：一把 Key 一项；group = providerId（标题显示名称，空则域名）──

interface KeyRow {
  id: string
  type: 'key'
  group: string
  providerId: string
  slot: AiKeySlot
}

/**
 * 行用量呈现状态：loading / error / plain 与两类监控数据。
 * loading / error 的 `cards` 标记终态形态（智谱卡面板 / DeepSeek 行内）——占位高度随之，
 * 加载 → 数据零跳行高。
 */
type RowUsage =
  | { kind: 'plain'; masked: string }
  | { kind: 'loading'; masked: string; cards: boolean }
  | { kind: 'error'; masked: string; error: string; cards: boolean }
  | { kind: 'zhipu'; masked: string; expired: boolean; view: ZhipuUsage }
  | { kind: 'deepseek'; masked: string; view: DeepseekUsage }

interface DisplayRow extends KeyRow {
  usage: RowUsage
}

const selectedIndex = ref(0)
const appStore = useAppStore()
/** 缓存 key = `${providerId}:${slotId}`，避免跨提供商 slot.id 碰撞 */
const monitorByKeyId = reactive<Record<string, KeyMonitor>>({})
const loadingByKey = reactive<Record<string, boolean>>({})
const nowMs = ref(Date.now())
let countdownTimer: ReturnType<typeof setInterval> | null = null
/** 监控拉取世代：进入/获焦/改配置并发重拉时丢弃过期响应 */
let monitorFetchGen = 0

function monitorCacheKey(providerId: string, slotId: string): string {
  return `${providerId}:${slotId}`
}

const keyRows = computed<KeyRow[]>(() => {
  const out: KeyRow[] = []
  for (const p of config.providers) {
    for (const slot of p.keys ?? []) {
      out.push({
        id: monitorCacheKey(p.id, slot.id),
        type: 'key',
        group: p.id,
        providerId: p.id,
        slot,
      })
    }
  }
  return out
})

/** 删 Key / 提供商后清监控缓存，避免 stale series / loading 状态残留 */
watch(
  () => keyRows.value.map((r) => r.id).join('\0'),
  () => {
    const live = new Set(keyRows.value.map((r) => r.id))
    for (const id of Object.keys(monitorByKeyId)) {
      if (!live.has(id)) delete monitorByKeyId[id]
    }
    for (const id of Object.keys(loadingByKey)) {
      if (!live.has(id)) delete loadingByKey[id]
    }
  },
)

/** 分组标题 = 名称（空则域名） */
function groupTitle(providerId: string): string {
  const p = getProviderById(providerId)
  if (!p) return t('ai-providers.unnamedProvider')
  return providerDisplayName(p)
}

/** 监控状态 → 行呈现数据（loading 仅在首次拉取、无缓存时出现）。 */
function usageOf(row: KeyRow): RowUsage {
  const masked = maskKey(row.slot.apiKey) || t('ai-providers.noKey')
  const m = monitorByKeyId[row.id]
  if (!m) {
    if (!loadingByKey[row.id]) return { kind: 'plain', masked }
    const p = getProviderById(row.providerId)
    const cards = !!p && resolveUsageKind(p) === 'zhipu-coding-plan'
    return { kind: 'loading', masked, cards }
  }
  if (m.error) return { kind: 'error', masked, error: m.error, cards: m.kind === 'zhipu' }
  if (m.kind === 'zhipu') {
    return { kind: 'zhipu', masked, expired: m.expired, view: buildZhipuUsage(m, nowMs.value) }
  }
  return { kind: 'deepseek', masked, view: buildDeepseekUsage(m) }
}

/** 行列表（用量数据随 monitor / 倒计时重算）。 */
const rows = computed<DisplayRow[]>(() =>
  keyRows.value.map((row) => ({ ...row, usage: usageOf(row) })),
)

/** 标题右侧档位标签（智谱），无档位零渲染。 */
function planTag(row: DisplayRow): string {
  return row.usage.kind === 'zhipu' ? row.usage.view.plan : ''
}

/** 仪表 tone → 卡值语义色类（scoped 类，避免被 .usage-card-value 的基础色覆盖）。 */
const TONE_CLASS: Record<UsageMeterTone, string> = {
  accent: 'is-accent',
  warning: 'is-warning',
  danger: 'is-danger',
}

/** 配额窗 tooltip：已用百分比 + 距重置时间。 */
function windowHint(w: UsageWindow): string {
  const used = t('ai-providers.windowUsed', { label: w.label, percent: w.percent })
  if (!w.resetAt) return used
  return `${used} · ${t('ai-providers.windowReset', { remain: w.remain })}`
}

/** 30d 卡主数值指标：tokens 优先，无 tokens 回退调用次数，全空横杠。 */
function usage30dMetric(u: ZhipuUsage): 'tokens' | 'calls' | 'none' {
  if (u.totalTokens > 0) return 'tokens'
  if (u.totalCalls > 0) return 'calls'
  return 'none'
}

/** 30d 卡渲染条件：tokens / 调用次数任一非零（只有曲线没有总量属坏数据，不渲染）。 */
function has30d(u: ZhipuUsage): boolean {
  return usage30dMetric(u) !== 'none'
}

/** 智谱用量卡整体渲染条件：无窗口也无 30d 数据（空配额响应）时零副标题，仅标题行。 */
function hasZhipuUsage(u: ZhipuUsage): boolean {
  return u.windows.length > 0 || has30d(u)
}

/**
 * 配额卡网格：窗口卡等宽 + 30d 卡加宽。列数随实际渲染的卡数收缩（5h/7d 是独立窗口，
 * 任意缺失只渲染另一条）——不做显式 gridColumn 定位，避免缺窗时留下空洞列。
 */
function usageGridStyle(view: ZhipuUsage): Record<string, string> {
  const cols = view.windows.map(() => 'minmax(0, 1fr)')
  if (has30d(view)) cols.push('minmax(0, 1.35fr)')
  return { gridTemplateColumns: cols.join(' ') }
}

/** 30d 卡主数值（数字与单位分档排版：18px 数字 + 12px 单位）。 */
function usage30dNum(u: ZhipuUsage): string {
  const m = usage30dMetric(u)
  if (m === 'tokens') return formatCompactCount(u.totalTokens)
  if (m === 'calls') return formatCompactCount(u.totalCalls)
  return '—'
}

/** 30d 卡数值单位（全空时留空，仅横杠）。 */
function usage30dUnit(u: ZhipuUsage): string {
  const m = usage30dMetric(u)
  if (m === 'tokens') return t('ai-providers.tokensUnit')
  if (m === 'calls') return t('ai-providers.callsUnit')
  return ''
}

/** 30d tooltip：调用次数 · tokens（数据完整版）。 */
function usage30dText(u: ZhipuUsage): string {
  const parts: string[] = []
  if (u.totalCalls > 0) {
    parts.push(t('ai-providers.callsCount', { n: formatCompactCount(u.totalCalls) }))
  }
  if (u.totalTokens > 0) {
    parts.push(t('ai-providers.tokensCount', { n: formatCompactCount(u.totalTokens) }))
  }
  return parts.join(' · ') || '—'
}

/** 30d 总量 tooltip。 */
function totalHint(u: ZhipuUsage): string {
  return `${t('ai-providers.usage30d')} · ${usage30dText(u)}`
}

/** 30d 曲线 tooltip：区间 + 单日峰值。 */
function chartHint(u: ZhipuUsage): string {
  return `${t('ai-providers.usage30d')} · ${t('ai-providers.usage30dPeak', {
    value: formatCompactCount(Math.max(...u.series)),
  })}`
}

/** 余额行 tooltip：余额不足前置状态段 + 逐币种充值 / 赠送拆分（行内只留金额本体）。 */
function balanceTooltip(view: DeepseekUsage): string {
  const parts: string[] = []
  if (!view.isAvailable) parts.push(t('ai-providers.insufficientBalance'))
  for (const b of view.balances) {
    parts.push(
      t('ai-providers.balanceBreakdown', {
        toppedUp: `${b.symbol}${b.toppedUp}`,
        granted: `${b.symbol}${b.granted}`,
      }),
    )
  }
  if (parts.length === 0) return t('ai-providers.available')
  return parts.join(' · ')
}

// ─── 粘贴 ───────────────────────────────────────────────────

async function pasteField(text: string, label: string) {
  const value = text.trim()
  if (!value) {
    showToast(t('ai-providers.fieldEmpty', { name: label }), { kind: 'error' })
    return
  }
  try {
    // Rust 判定目标输入区：目标无输入区时回退纯复制（copied）
    const outcome = await pasteOut(value)
    // invoke 返回时窗口已被 Rust hide（粘贴链路主窗隐藏），外部 toast 照常展示
    showToast(outcome === 'copied' ? t('common.copied') : t('common.pasted'))
  } catch (e) {
    showToast(toErrorMessage(e, t('ai-providers.pasteFailed')), { kind: 'error' })
  }
}

function onExecute(row: KeyRow) {
  openEditKey(row)
}

// ─── Cmd+Enter 动作面板 ─────────────────────────────────────

const panelRef = ref<HTMLElement>()
const actionTarget = ref<KeyRow | null>(null)

const actionMenuItems = computed<PanelItem[]>(() => {
  const row = actionTarget.value
  if (!row) return []
  const p = getProviderById(row.providerId)
  const models = p?.models.filter((m) => m.trim()) ?? []
  // 统一「粘贴 + 对象」；多模型时每条模型名本身即对象
  const items: PanelItem[] = [
    {
      type: 'item',
      key: 'paste-key',
      label: t('ai-providers.paste', { name: 'Key' }),
      icon: 'i-ri-key-2-line',
      disabled: !row.slot.apiKey.trim(),
    },
    {
      type: 'item',
      key: 'paste-url',
      label: t('ai-providers.paste', { name: 'OpenAI Chat URL' }),
      icon: 'i-ri-links-line',
      disabled: !p?.chatEndpoint.trim(),
    },
  ]
  // 声明了 Responses 端点（与 chat 端点分立）才出现对应粘贴项
  if (p?.responsesEndpoint.trim()) {
    items.push({
      type: 'item',
      key: 'paste-responses-url',
      label: t('ai-providers.paste', { name: 'OpenAI Responses URL' }),
      icon: 'i-ri-links-line',
    })
  }
  if (p?.anthropicEndpoint.trim()) {
    items.push({
      type: 'item',
      key: 'paste-anthropic-url',
      label: t('ai-providers.paste', { name: 'Anthropic Messages URL' }),
      icon: 'i-ri-links-line',
    })
  }
  if (models.length === 0) {
    items.push({
      type: 'item',
      key: 'paste-model',
      label: t('ai-providers.paste', { name: t('ai-providers.modelLabel') }),
      icon: 'i-ri-cpu-line',
      disabled: true,
    })
  } else {
    for (const m of models) {
      items.push({
        type: 'item',
        key: `paste-model:${m}`,
        label: t('ai-providers.paste', { name: m }),
        icon: 'i-ri-cpu-line',
      })
    }
  }
  if ((p?.keys.length ?? 0) > 1) {
    items.push(
      { type: 'divider' },
      {
        type: 'item',
        key: 'delete-key',
        label: t('ai-providers.deleteKey'),
        icon: 'i-ri-delete-bin-line',
        danger: true,
      },
    )
  }
  return items
})

const {
  open: panelOpen,
  menuIndex,
  close: closePanel,
  toggleOpen,
  onMenuClick,
} = useActionPanel({
  panelRef: panelRef as Ref<HTMLElement | undefined>,
  getItems: () => actionMenuItems.value,
  canOpen: () => {
    if (showProviderModal.value || showKeyModal.value) return false
    if (keyRows.value.length === 0) return false
    return true
  },
  beforeOpen: () => {
    actionTarget.value = keyRows.value[selectedIndex.value] ?? null
  },
  onSelect: (key) => {
    const row = actionTarget.value
    closePanel()
    if (!row || key == null) return
    const k = String(key)
    const p = getProviderById(row.providerId)
    if (k === 'paste-key') void pasteField(row.slot.apiKey, 'Key')
    else if (k === 'paste-url' && p) void pasteField(p.chatEndpoint, 'OpenAI Chat URL')
    else if (k === 'paste-responses-url' && p)
      void pasteField(p.responsesEndpoint, 'OpenAI Responses URL')
    else if (k === 'paste-anthropic-url' && p)
      void pasteField(p.anthropicEndpoint, 'Anthropic Messages URL')
    else if (k.startsWith('paste-model:'))
      void pasteField(k.slice('paste-model:'.length), t('ai-providers.modelLabel'))
    else if (k === 'delete-key') {
      removeKeyFromProvider(row.providerId, row.slot.id)
      showToast(t('ai-providers.keyDeleted'))
    }
  },
})

// ─── 提供商弹窗 ─────────────────────────────────────────────

const showProviderModal = ref(false)
const providerModalMode = ref<'create' | 'edit'>('create')
const editingProviderId = ref('')
const createKeyVisible = ref(false)
const providerForm = ref({
  name: '',
  chatEndpoint: '',
  responsesEndpoint: '',
  anthropicEndpoint: '',
  models: [''] as string[],
  firstKeyLabel: t('ai-providers.default'),
  firstKey: '',
})

/** 与列表展示一致：名称留空时 = URL 推导域名（空 URL 用示例 endpoint → OPENAI） */
const EXAMPLE_ENDPOINT = 'https://api.openai.com/v1'
/** Responses 线协议端点示例（基目录，客户端自行追加 /responses；可选字段，空 = 不导出） */
const EXAMPLE_RESPONSES_ENDPOINT = 'https://api.openai.com/v1'
/** Anthropic Messages 线协议端点示例（智谱官方兼容端点；可选字段，空 = 不参与网关路由） */
const EXAMPLE_ANTHROPIC_ENDPOINT = 'https://open.bigmodel.cn/api/anthropic'
const nameFieldPlaceholder = computed(() =>
  providerLabelFromUrl(providerForm.value.chatEndpoint.trim() || EXAMPLE_ENDPOINT, 'OPENAI'),
)

function openCreateProvider() {
  providerModalMode.value = 'create'
  editingProviderId.value = ''
  createKeyVisible.value = false
  providerForm.value = {
    name: '',
    chatEndpoint: '',
    responsesEndpoint: '',
    anthropicEndpoint: '',
    models: [''],
    firstKeyLabel: t('ai-providers.default'),
    firstKey: '',
  }
  showProviderModal.value = true
}

watch(createProviderTick, () => {
  openCreateProvider()
})

function defaultProviderName(endpoint: string): string {
  return providerLabelFromUrl(endpoint.trim(), '')
}

function openEditProvider(providerId: string) {
  const p = getProviderById(providerId)
  if (!p) return
  providerModalMode.value = 'edit'
  editingProviderId.value = p.id
  // 已配置但未写 name：表单直接填域名默认值
  providerForm.value = {
    name: p.name.trim() || defaultProviderName(p.chatEndpoint),
    chatEndpoint: p.chatEndpoint,
    responsesEndpoint: p.responsesEndpoint ?? '',
    anthropicEndpoint: p.anthropicEndpoint ?? '',
    models: p.models.length ? [...p.models] : [''],
    firstKeyLabel: '',
    firstKey: '',
  }
  showProviderModal.value = true
}

function saveProvider() {
  const models = providerForm.value.models.map((m) => m.trim()).filter(Boolean)
  const chatEndpoint = providerForm.value.chatEndpoint.trim()
  const responsesEndpoint = providerForm.value.responsesEndpoint.trim()
  const anthropicEndpoint = providerForm.value.anthropicEndpoint.trim()
  // 有 URL 时名称空则落盘域名默认，避免一直「虚」占位
  const name = providerForm.value.name.trim() || defaultProviderName(chatEndpoint)

  if (providerModalMode.value === 'create') {
    const apiKey = providerForm.value.firstKey.trim()
    if (!chatEndpoint) {
      showToast(t('ai-providers.urlRequired'), { kind: 'error' })
      return
    }
    if (!apiKey) {
      showToast(t('ai-providers.keyRequired'), { kind: 'error' })
      return
    }
    const label = providerForm.value.firstKeyLabel.trim() || t('ai-providers.default')
    const slot = newKeySlot(label, apiKey)
    addAiProvider({
      name,
      chatEndpoint,
      responsesEndpoint,
      anthropicEndpoint,
      models,
      keys: [slot],
    })
  } else if (editingProviderId.value) {
    if (!chatEndpoint) {
      showToast(t('ai-providers.urlRequired'), { kind: 'error' })
      return
    }
    updateAiProvider(editingProviderId.value, {
      name,
      chatEndpoint,
      responsesEndpoint,
      anthropicEndpoint,
      models,
    })
  }
  showProviderModal.value = false
}

function removeProviderAndClose() {
  if (!editingProviderId.value) return
  const id = editingProviderId.value
  showProviderModal.value = false
  removeAiProvider(id)
}

// ─── Key 弹窗 ───────────────────────────────────────────────

const showKeyModal = ref(false)
const keyModalMode = ref<'create' | 'edit'>('create')
const keyEditVisible = ref(false)
const keyFormProviderId = ref('')
const keyFormKeyId = ref('')
const keyForm = ref({ label: '', apiKey: '' })

const canDeleteKey = computed(() => {
  const p = getProviderById(keyFormProviderId.value)
  return (p?.keys.length ?? 0) > 1
})

function openCreateKey(providerId: string) {
  if (!providerId) return
  keyModalMode.value = 'create'
  keyFormProviderId.value = providerId
  keyFormKeyId.value = ''
  keyEditVisible.value = false
  const p = getProviderById(providerId)
  const n = (p?.keys.length ?? 0) + 1
  keyForm.value = { label: `Key ${n}`, apiKey: '' }
  showKeyModal.value = true
}

function openEditKey(row: KeyRow) {
  keyModalMode.value = 'edit'
  keyFormProviderId.value = row.providerId
  keyFormKeyId.value = row.slot.id
  keyEditVisible.value = false
  keyForm.value = { label: row.slot.label, apiKey: row.slot.apiKey }
  showKeyModal.value = true
}

function saveKey() {
  const pid = keyFormProviderId.value
  const p = getProviderById(pid)
  if (!p) {
    showKeyModal.value = false
    return
  }
  const label = keyForm.value.label.trim() || 'Key'
  const apiKey = keyForm.value.apiKey

  if (keyModalMode.value === 'create') {
    const id = addKeyToProvider(pid, label)
    const slot = p.keys.find((k) => k.id === id)
    if (slot) slot.apiKey = apiKey
  } else {
    const slot = p.keys.find((k) => k.id === keyFormKeyId.value)
    if (slot) {
      slot.label = label
      slot.apiKey = apiKey
    }
  }
  showKeyModal.value = false
}

function removeKeyAndClose() {
  if (!canDeleteKey.value) return
  removeKeyFromProvider(keyFormProviderId.value, keyFormKeyId.value)
  showKeyModal.value = false
}

// ─── 列表项额度/余额拉取 ────────────────────────────────────

async function fetchZhipuForSlot(cacheKey: string, apiKey: string, gen: number) {
  if (!apiKey.trim()) return
  loadingByKey[cacheKey] = true
  try {
    const raw = await invoke<Record<string, unknown>>(CMD.aiProvidersZhipuQuota, {
      apiKey: apiKey.trim(),
    })
    if (gen !== monitorFetchGen) return
    const mon = normalizeZhipuMonitor(raw)
    mon.tokensSeries = Array.isArray(mon.tokensSeries)
      ? mon.tokensSeries.map((n) => (Number.isFinite(n) ? n : 0))
      : []
    monitorByKeyId[cacheKey] = mon
  } catch (e) {
    if (gen !== monitorFetchGen) return
    monitorByKeyId[cacheKey] = {
      kind: 'zhipu',
      level: 'unknown',
      expired: false,
      totalCalls: 0,
      totalTokens: 0,
      tokensSeries: [],
      error: e instanceof Error ? e.message : String(e),
    }
  } finally {
    if (gen === monitorFetchGen) loadingByKey[cacheKey] = false
  }
}

async function fetchDeepseekForSlot(
  cacheKey: string,
  apiKey: string,
  endpoint: string,
  gen: number,
) {
  if (!apiKey.trim()) return
  loadingByKey[cacheKey] = true
  try {
    const raw = await invoke<Record<string, unknown>>(CMD.aiProvidersDeepseekBalance, {
      apiKey: apiKey.trim(),
      endpoint: endpoint.trim(),
    })
    if (gen !== monitorFetchGen) return
    monitorByKeyId[cacheKey] = normalizeDeepseekBalance(raw)
  } catch (e) {
    if (gen !== monitorFetchGen) return
    monitorByKeyId[cacheKey] = {
      kind: 'deepseek',
      isAvailable: false,
      balanceInfos: [],
      error: e instanceof Error ? e.message : String(e),
    }
  } finally {
    if (gen === monitorFetchGen) loadingByKey[cacheKey] = false
  }
}

async function refreshAllMonitors() {
  const gen = ++monitorFetchGen
  // 指纹变化时清掉无监控类型的旧缓存（如 DeepSeek→OpenAI）
  const liveKeys = new Set<string>()
  const tasks: Promise<void>[] = []
  for (const p of config.providers) {
    const kind = resolveUsageKind(p)
    for (const slot of p.keys ?? []) {
      if (!slot.apiKey.trim()) continue
      const ck = monitorCacheKey(p.id, slot.id)
      if (kind === 'zhipu-coding-plan') {
        liveKeys.add(ck)
        tasks.push(fetchZhipuForSlot(ck, slot.apiKey, gen))
      } else if (kind === 'deepseek-balance') {
        liveKeys.add(ck)
        tasks.push(fetchDeepseekForSlot(ck, slot.apiKey, p.chatEndpoint, gen))
      }
    }
  }
  // 非监控端点：立刻清掉该 key 的旧 monitor（不依赖 key 删除）
  if (gen === monitorFetchGen) {
    for (const id of Object.keys(monitorByKeyId)) {
      if (!liveKeys.has(id)) delete monitorByKeyId[id]
    }
    for (const id of Object.keys(loadingByKey)) {
      if (!liveKeys.has(id)) delete loadingByKey[id]
    }
  }
  await Promise.all(tasks)
}

// 配置指纹变化（改 Key / 端点）重拉；初次与重进统一走 onActivated（用量是实时数据，进来看最新）
watch(
  () =>
    config.providers
      .map((p) => {
        const kind = resolveUsageKind(p)
        const keys = (p.keys ?? []).map((k) => `${k.id}:${k.apiKey}`).join(',')
        return `${p.id}|${p.chatEndpoint}|${kind}|${keys}`
      })
      .join('\n'),
  () => {
    void refreshAllMonitors()
  },
)

watch(
  () => keyRows.value.length,
  (n) => {
    if (selectedIndex.value >= n) selectedIndex.value = Math.max(0, n - 1)
  },
)

/**
 * 用量是实时数据：每次进入扩展拉最新（KeepAlive 首挂载/重进均触发 activated，不沿用缓存）；
 * 窗口唤起获焦补刷（获焦回调自带激活判断，deactivated 期间跳过）。拉取期间旧值原地保留
 * 静默替换，无缓存（首次进入）才显示加载态。
 */
function refreshMonitorsIfActive() {
  if (appStore.activeExtId === 'ai-providers') void refreshAllMonitors()
}

onMounted(() => {
  startCountdown()
  window.addEventListener('window-focused', refreshMonitorsIfActive)
})
onActivated(() => {
  startCountdown()
  void refreshAllMonitors()
})
onDeactivated(() => {
  stopCountdown()
})
onUnmounted(() => {
  stopCountdown()
  window.removeEventListener('window-focused', refreshMonitorsIfActive)
})

function startCountdown() {
  if (countdownTimer) return
  countdownTimer = setInterval(() => {
    nowMs.value = Date.now()
  }, 30_000)
}

function stopCountdown() {
  if (countdownTimer) {
    clearInterval(countdownTimer)
    countdownTimer = null
  }
}
</script>

<style scoped>
/* 卡片式用量面板（智谱）：标签在左、大数值在右、下方进度/曲线、右下角重置说明。
   网格的列模板由 usageGridStyle 内联注入（列数随实际卡数收缩） */
.usage-cards {
  display: grid;
  gap: 12px;
  width: 100%;
  min-width: 0;
}

.usage-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  /* 行高统一基准：有 caption 的窗口卡自然高度（padding 20 + head 21 + gap 8 + bar 6 +
     gap 8 + caption 16）。min-height 让无 caption / 无曲线的卡与加载 / 失败占位
     （usage-placeholder-tall）全部同高——跨行零跳变（加载→数据、缺重置时间不塌陷） */
  min-height: 79px;
  padding: 10px 12px;
  border: 1px solid var(--color-divider);
  border-radius: var(--radius-panel);
  font-variant-numeric: tabular-nums;
}

.usage-card-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}

.usage-card-label {
  color: var(--color-text-secondary);
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.usage-card-value {
  flex: none;
  color: var(--color-text-primary);
  font-size: 18px;
  font-weight: 600;
  line-height: 1;
  letter-spacing: -0.01em;
}

/* 数值分档排版：数字 18 承载数量级，单位 12 从属（% / tokens / 次），
   与余额卡 ¥ 符号弱化同族——色随卡值 tone 继承。符号型单位（%）紧贴数字，
   词型单位（tokens / 次）留一个词距 */
.usage-unit {
  margin-left: 2px;
  font-size: 12px;
  font-weight: 500;
}

.usage-unit-word {
  margin-left: 4px;
}

/* 阈值色：同 specificity 下用复合类覆盖基础 primary 色 */
.usage-card-value.is-accent {
  color: var(--color-accent);
}

.usage-card-value.is-warning {
  color: var(--color-warning);
}

.usage-card-value.is-danger {
  color: var(--color-danger);
}

.usage-card-bar {
  display: flex;
  align-items: center;
  min-width: 0;
}

.usage-card-caption {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 3px;
  margin-top: auto;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 16px;
  white-space: nowrap;
  overflow: hidden;
}

/* 倒计时时钟图标（紧凑 remain 值的语义锚点） */
.usage-card-caption i {
  flex: none;
  font-size: 11px;
}

.usage-card-chart {
  display: flex;
  flex: 1;
  align-items: center;
  min-width: 0;
  margin-top: 2px;
}

/* loading / 错误：占位高度随终态形态（tall = 智谱满高卡面板 / 行内 = DeepSeek 单行），数据到达零跳行高 */
.usage-placeholder {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  min-width: 0;
}

.usage-placeholder-tall {
  min-height: 79px;
}

/* 错误是可读内容（可能长文本），左对齐顺文本流；loading 是瞬态居中 */
.usage-placeholder-error {
  justify-content: flex-start;
}

.usage-key {
  color: var(--color-text-muted);
  font-size: 12px;
  font-weight: 400;
}

/* 档位 / 过期标签：浅染底走 token（业务侧不自行 color-mix accent） */
.plan-tag,
.status-tag {
  flex: none;
  padding: 0 5px;
  border-radius: 4px;
  font-size: 12px;
  font-weight: 600;
  line-height: 16px;
  letter-spacing: 0.02em;
}

.plan-tag {
  background: var(--accent-line-soft);
  color: var(--color-accent);
}

.status-tag {
  background: var(--color-danger-soft);
  color: var(--color-danger);
}

.usage-state {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--color-text-muted);
}

.usage-state i {
  font-size: 11px;
}

.usage-error {
  color: var(--color-danger);
}

/* 后端错误串可能很长：行内截断 + title 全文，不撑破行（见 design.md 错误提示） */
.usage-error-text {
  max-width: 340px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 卡面板形态行体：key 行置顶 + 下方卡面板/占位 */
.usage-stack {
  display: flex;
  flex-direction: column;
  gap: 4px;
  width: 100%;
  min-width: 0;
}

/* DeepSeek 行内余额（BaseMeta 分段）：金额本体 primary，货币符号弱化，
   余额不足 danger 段；充值 / 赠送拆分在 tooltip。flex none 防 key 截断时被连带挤压 */
.usage-balance-main {
  flex: none;
  color: var(--color-text-primary);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.usage-balance-symbol {
  color: var(--color-text-muted);
  font-weight: 500;
}

.usage-balance-status {
  flex: none;
  color: var(--color-danger);
  font-weight: 500;
}

.usage-balance-ok {
  color: var(--color-success);
}
</style>
