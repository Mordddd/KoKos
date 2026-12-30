<script lang="ts">
	import { fly, fade } from 'svelte/transition';
	import { toast } from '$lib/stores/toast.svelte';
	import Icon from './Icon.svelte';
</script>

<div class="toast-host no-print" aria-live="polite" aria-atomic="true">
	{#each toast.items as item (item.id)}
		<div
			class="toast glass toast-{item.kind}"
			role="status"
			in:fly={{ y: 12, duration: 180 }}
			out:fade={{ duration: 140 }}
		>
			<span class="toast-ico">
				<Icon name={item.kind === 'ok' ? 'check' : item.kind === 'error' ? 'danger' : 'info'} size={16} />
			</span>
			<span class="toast-msg">{item.message}</span>
			<button
				type="button"
				class="toast-x"
				onclick={() => toast.dismiss(item.id)}
				aria-label="Tutup pemberitahuan"
			>
				<Icon name="close" size={14} />
			</button>
		</div>
	{/each}
</div>

<style>
	.toast-host {
		position: fixed;
		right: var(--s-5);
		bottom: var(--s-5);
		z-index: 120;
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		max-width: 360px;
		pointer-events: none;
	}
	.toast {
		pointer-events: auto;
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding: var(--s-3) var(--s-3) var(--s-3) var(--s-4);
		border-radius: var(--r-md);
		font-size: 13px;
		color: var(--text);
		box-shadow: var(--shadow-lg);
	}
	.toast-ico {
		display: flex;
		color: var(--text-muted);
	}
	.toast-ok .toast-ico {
		color: var(--paid);
	}
	.toast-error .toast-ico {
		color: var(--overdue);
	}
	.toast-msg {
		flex: 1;
		line-height: 1.4;
	}
	.toast-x {
		display: flex;
		padding: 4px;
		border: 0;
		background: transparent;
		color: var(--text-muted);
		border-radius: 6px;
	}
	.toast-x:hover {
		background: var(--surface-hover);
		color: var(--text);
	}
	@media (max-width: 600px) {
		.toast-host {
			left: var(--s-3);
			right: var(--s-3);
			bottom: 72px;
			max-width: none;
		}
	}
</style>
