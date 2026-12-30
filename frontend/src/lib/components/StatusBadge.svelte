<script lang="ts">
	import { statusLabel } from '$lib/format';

	type Props = {
		status: string;
		label?: string;
	};

	let { status, label }: Props = $props();

	const tone = $derived(
		status === 'paid' || status === 'available' || status === 'accepted'
			? 'paid'
			: status === 'partial' || status === 'pending' || status === 'maintenance' || status === 'unpaid'
				? 'pending'
				: status === 'overdue' || status === 'rejected'
					? 'overdue'
					: 'neutral'
	);
</script>

<span class="badge badge-{tone}">
	<span class="dot" aria-hidden="true"></span>
	<span>{label ?? statusLabel(status)}</span>
</span>

<style>
	.badge {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 24px;
		padding: 0 8px;
		border-radius: 6px;
		font-size: 12px;
		font-weight: 500;
		white-space: nowrap;
		line-height: 1;
	}
	.dot {
		width: 6px;
		height: 6px;
		border-radius: 999px;
		background: currentColor;
		flex-shrink: 0;
	}
	.badge-paid {
		background: var(--paid-soft);
		color: var(--paid);
	}
	.badge-pending {
		background: var(--pending-soft);
		color: var(--pending);
	}
	.badge-overdue {
		background: var(--overdue-soft);
		color: var(--overdue);
	}
	.badge-neutral {
		background: var(--neutral-soft);
		color: var(--neutral);
	}
</style>
