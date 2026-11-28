<template>
  <div flex="~ col">
    <BaseList
      :items="items"
      v-model:selected-index="selectedIndex"
      :group-field="groupField"
      :group-title="(g: string) => g"
      :keyboard-active="!panelOpen && !showEditModal && !deletingSub"
      :action-hint="(item: SubscriptionRow) => item.type === 'subscription'"
      @execute="onExecute"
      @contextmenu="toggleOpen"
    >
      <template #item="{ item }">
        <!-- 添加订阅：顶部独立「通用」组的动作行（与其他行一样可键盘选中回车） -->
        <BaseListItem v-if="item.type === 'add'" :title="t('proxy.addSubscription')" />

        <!-- 激活订阅 accent 强调；点击行切换激活，更新/编辑走右键 / Cmd+Enter 动作面板 -->
        <BaseListItem
          v-else
          :title="item.sub.name || t('proxy.unnamedSubscription')"
          :tone="item.sub.id === config.activeSubscriptionId ? 'accent' : undefined"
        >
          <template #subtitle>
            <template v-if="item.sub.proxyCount">
              <span truncate>{{
                t('proxy.subscriptionCount', { count: item.sub.proxyCount })
              }}</span>
              <!-- 到期时间取自订阅响应头 subscription-userinfo；未提供则省略，过期标 danger -->
              <template v-if="formatSubExpiry(item.sub.expiresAt)">
                <span text="muted" shrink="0" ml="3">·</span>
                <span
                  :text="isSubExpired(item.sub.expiresAt) ? 'danger' : 'muted'"
                  shrink="0"
                  ml="2"
                  whitespace="nowrap"
                  >{{
                    t('proxy.subscriptionExpires', { date: formatSubExpiry(item.sub.expiresAt) })
                  }}</span
                >
              </template>
            </template>
            <span v-else truncate>{{ item.sub.url || t('proxy.notConfigured') }}</span>
            <!-- 自动更新失败标记（Rust 拉取失败的持久化原因，悬停可见）：后台静默路径
                 曾只进 console，用户无从发现订阅已陈旧；成功拉取即清除 -->
            <template v-if="item.sub.lastError">
              <span text="muted" shrink="0" ml="3">·</span>
              <span
                text="danger"
                shrink="0"
                ml="2"
                whitespace="nowrap"
                :title="item.sub.lastError"
                >{{ t('proxy.autoUpdateFailed') }}</span
              >
            </template>
          </template>
          <!-- 更新动作在面板触发后即关面板：行尾 spinner 承载进行中反馈（原行内按钮） -->
          <template #trailing>
            <i
              v-if="updatingSubId === item.sub.id"
              class="i-ri-loader-4-line text-sm text-muted animate-spin"
            />
          </template>
        </BaseListItem>
      </template>
    </BaseList>

    <!-- Cmd+Enter / 右键 动作面板（更新 / 编辑） -->
    <Teleport to="body">
      <Transition name="ui-popup" appear>
        <div
          v-if="panelOpen"
          :ref="setPanelRef"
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

    <BaseEmptyState v-if="items.length === 0" icon="i-ri-rss-line" :title="t('common.noResults')" />

    <!-- 订阅编辑弹窗 -->
    <BaseDialog
      v-if="showEditModal"
      :title="isCreating ? t('proxy.addSubscription') : t('proxy.editSubscription')"
      variant="form"
      size="md"
      show-footer
      :ok-label="t('common.save')"
      @confirm="saveSub"
      @cancel="closeEditModal"
    >
      <div flex="~ col" gap="3">
        <div class="form-field">
          <span class="form-label">{{ t('proxy.subscriptionName') }}</span>
          <BaseInput
            v-model="editForm.name"
            :placeholder="t('proxy.subscriptionNamePlaceholder')"
          />
        </div>
        <div class="form-field">
          <span class="form-label">{{ t('proxy.subscriptionUrl') }}</span>
          <BaseInput v-model="editForm.url" :placeholder="t('proxy.subscriptionUrlPlaceholder')" />
        </div>
      </div>
      <template #footer-start>
        <BaseButton
          v-if="!isCreating && config.subscriptions.length > 1"
          variant="danger"
          @click="confirmRemoveFromModal"
        >
          {{ t('common.delete') }}
        </BaseButton>
      </template>
    </BaseDialog>

    <!-- 删除订阅确认 -->
    <BaseDialog
      v-if="deletingSub"
      :title="t('proxy.deleteSubscription')"
      size="sm"
      show-footer
      :ok-label="t('common.delete')"
      @confirm="doRemoveSub"
      @cancel="deletingSub = null"
    >
      <div text="sm secondary">
        {{ t('proxy.deleteConfirm', { name: deletingSub.name || t('proxy.unnamedSubscription') }) }}
      </div>
    </BaseDialog>
  </div>
</template>

<script setup lang="ts">
import BaseList from '@/components/ui/BaseList.vue'
import BaseListItem from '@/components/ui/BaseListItem.vue'
import BaseDialog from '@/components/ui/BaseDialog.vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseInput from '@/components/ui/BaseInput.vue'
import BaseEmptyState from '@/components/ui/BaseEmptyState.vue'
import BaseDropdownItems from '@/components/ui/BaseDropdownItems.vue'
import { t } from '@/runtime/i18n'
import { useScreenSummary } from '@/composables/useScreenSummary'
import { formatSubExpiry, isSubExpired } from '../logic'
import { useSubscriptions, type SubscriptionRow } from '../useSubscriptions'

const {
  items,
  selectedIndex,
  config,
  onExecute,
  showEditModal,
  isCreating,
  closeEditModal,
  saveSub,
  editForm,
  confirmRemoveFromModal,
  deletingSub,
  doRemoveSub,
  updatingSubId,
  panelOpen,
  actionMenuItems,
  menuIndex,
  setPanelRef,
  toggleOpen,
  onMenuClick,
} = useSubscriptions()

/// 分组：置顶「添加订阅」动作行独立一组；其下订阅列表一组
const groupField = (item: SubscriptionRow) =>
  item.type === 'add' ? t('proxy.group.general') : t('proxy.group.subscription')

/// 最近使用行副标题：订阅总数 + 当前激活订阅名（未命名订阅只显示总数）。
const summaryProvider = () => {
  const count = t('proxy.subscriptionTotal', { count: config.subscriptions.length })
  const active = config.subscriptions.find((s) => s.id === config.activeSubscriptionId)
  return active?.name ? `${count} · ${active.name}` : count
}
useScreenSummary(summaryProvider)
</script>
