<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';

	type Props = {
		icon?: 'inbox' | 'buildings' | 'bed' | 'users' | 'bill' | 'wallet' | 'bell' | 'chart' | 'card' | 'check';
		title: string;
		description?: string;
		action?: Snippet;
	};

	let { icon = 'inbox', title, description, action }: Props = $props();
</script>

<div class="empty">
	<div class="empty-ico">
		<Icon name={icon} size={22} />
	</div>
	<h3>{title}</h3>
	{#if description}
		<p>{description}</p>
	{/if}
	{#if action}
		<div class="empty-action">{@render action()}</div>
	{/if}
</div>

<style>
	.empty {
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		text-align: center;
		padding: var(--s-10) var(--s-6);
		gap: var(--s-2);
	}
	.empty-ico {
		width: 44px;
		height: 44px;
		border-radius: var(--r-md);
		background: var(--bg-subtle);
		color: var(--text-muted);
		display: flex;
		align-items: center;
		justify-content: center;
		margin-bottom: var(--s-1);
	}
	h3 {
		font-size: 15px;
		font-weight: 500;
		color: var(--text);
	}
	p {
		font-size: 13px;
		color: var(--text-muted);
		max-width: 340px;
	}
	.empty-action {
		margin-top: var(--s-3);
	}
</style>
