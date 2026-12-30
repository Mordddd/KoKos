<script lang="ts">
	import type { Snippet } from 'svelte';
	import { fade, scale } from 'svelte/transition';
	import Icon from './Icon.svelte';

	type Props = {
		open: boolean;
		title: string;
		subtitle?: string;
		width?: 'sm' | 'md' | 'lg' | 'xl';
		onclose: () => void;
		children: Snippet;
		footer?: Snippet;
	};

	let { open, title, subtitle, width = 'md', onclose, children, footer }: Props = $props();

	function handleKey(e: KeyboardEvent) {
		if (open && e.key === 'Escape') {
			onclose();
		}
	}

	const maxW = $derived(
		width === 'sm' ? '420px' : width === 'lg' ? '720px' : width === 'xl' ? '920px' : '540px'
	);
</script>

<svelte:window onkeydown={handleKey} />

{#if open}
	<div
		class="modal-backdrop no-print"
		role="presentation"
		transition:fade={{ duration: 150 }}
		onclick={(e) => {
			if (e.target === e.currentTarget) onclose();
		}}
	>
		<div
			class="modal-panel glass-panel"
			style="max-width:{maxW}"
			role="dialog"
			aria-modal="true"
			aria-label={title}
			transition:scale={{ start: 0.97, duration: 180, opacity: 0 }}
		>
			<div class="modal-head">
				<div class="modal-titles">
					<h2>{title}</h2>
					{#if subtitle}
						<p class="modal-sub">{subtitle}</p>
					{/if}
				</div>
				<button type="button" class="btn btn-ghost btn-icon btn-sm" onclick={onclose} aria-label="Tutup">
					<Icon name="close" size={18} />
				</button>
			</div>
			<div class="modal-body">
				{@render children()}
			</div>
			{#if footer}
				<div class="modal-foot">
					{@render footer()}
				</div>
			{/if}
		</div>
	</div>
{/if}

<style>
	.modal-backdrop {
		position: fixed;
		inset: 0;
		z-index: 80;
		display: flex;
		align-items: center;
		justify-content: center;
		padding: var(--s-4);
		background: rgba(25, 28, 24, 0.36);
		backdrop-filter: blur(4px);
		-webkit-backdrop-filter: blur(4px);
	}
	.modal-panel {
		width: 100%;
		max-height: calc(100vh - 32px);
		display: flex;
		flex-direction: column;
		border-radius: var(--r-xl);
		box-shadow: var(--shadow-lg);
		overflow: hidden;
	}
	.modal-head {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--s-4);
		padding: var(--s-5) var(--s-6) var(--s-4);
		border-bottom: 1px solid var(--border);
	}
	.modal-sub {
		font-size: 13px;
		color: var(--text-secondary);
		margin-top: 2px;
	}
	.modal-body {
		padding: var(--s-5) var(--s-6);
		overflow-y: auto;
	}
	.modal-foot {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: var(--s-2);
		padding: var(--s-4) var(--s-6);
		border-top: 1px solid var(--border);
		background: var(--bg-subtle);
	}
	@media (max-width: 600px) {
		.modal-backdrop {
			align-items: flex-end;
			padding: 0;
		}
		.modal-panel {
			border-radius: var(--r-xl) var(--r-xl) 0 0;
			max-height: 92vh;
		}
		.modal-head,
		.modal-body,
		.modal-foot {
			padding-left: var(--s-4);
			padding-right: var(--s-4);
		}
	}
</style>
