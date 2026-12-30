<script lang="ts">
	import Icon from './Icon.svelte';

	type Props = {
		page: number;
		perPage: number;
		total: number;
		onpage: (p: number) => void;
	};

	let { page, perPage, total, onpage }: Props = $props();
	const pages = $derived(Math.max(1, Math.ceil(total / perPage)));
	const start = $derived(total === 0 ? 0 : (page - 1) * perPage + 1);
	const end = $derived(Math.min(total, page * perPage));
</script>

{#if total > perPage}
	<div class="pager">
		<span class="pager-meta num">
			Menampilkan {start}–{end} dari {total}
		</span>
		<div class="pager-btns">
			<button
				type="button"
				class="btn btn-secondary btn-sm btn-icon"
				disabled={page <= 1}
				onclick={() => onpage(page - 1)}
				aria-label="Halaman sebelumnya"
			>
				<Icon name="arrowLeft" size={16} />
			</button>
			<span class="pager-num mono">{page}/{pages}</span>
			<button
				type="button"
				class="btn btn-secondary btn-sm btn-icon"
				disabled={page >= pages}
				onclick={() => onpage(page + 1)}
				aria-label="Halaman berikutnya"
			>
				<Icon name="arrowRight" size={16} />
			</button>
		</div>
	</div>
{/if}

<style>
	.pager {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
		padding: var(--s-3) var(--s-4);
		border-top: 1px solid var(--border);
		background: var(--surface);
	}
	.pager-meta {
		font-size: 13px;
		color: var(--text-muted);
	}
	.pager-btns {
		display: flex;
		align-items: center;
		gap: var(--s-2);
	}
	.pager-num {
		font-size: 12px;
		color: var(--text-secondary);
		min-width: 40px;
		text-align: center;
	}
</style>
