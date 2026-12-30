<script lang="ts">
	type Props = {
		number: string;
		status?: string;
	};

	let { number, status }: Props = $props();
	const dotTone = $derived(
		status === 'available'
			? 'var(--paid)'
			: status === 'maintenance'
				? 'var(--pending)'
				: status === 'occupied'
					? 'var(--accent)'
					: null
	);
</script>

<span class="room-tag mono">
	{#if dotTone}
		<span class="room-dot" style="background:{dotTone}" aria-hidden="true"></span>
	{/if}
	{number}
</span>

<style>
	.room-tag {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 24px;
		padding: 0 8px;
		border-radius: 6px;
		font-size: 12px;
		font-weight: 500;
		background: var(--bg-subtle);
		border: 1px solid var(--border);
		color: var(--text);
		white-space: nowrap;
	}
	.room-dot {
		width: 6px;
		height: 6px;
		border-radius: 999px;
		flex-shrink: 0;
	}
</style>
