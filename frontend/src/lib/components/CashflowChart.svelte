<script lang="ts">
	import { compactRupiah, rupiah } from '$lib/format';

	export type ChartPoint = {
		period: string;
		label: string;
		full_label: string;
		collected: number;
		billed: number;
		expenses: number;
	};

	type Props = {
		data: ChartPoint[];
		height?: number;
		showExpenses?: boolean;
	};

	let { data, height = 260, showExpenses = true }: Props = $props();
	let hovered = $state<number | null>(null);

	const maxVal = $derived.by(() => {
		let m = 1_000_000;
		for (const d of data) {
			m = Math.max(m, d.collected, d.billed, showExpenses ? d.expenses : 0);
		}
		// Round up to a neat step
		const step = m > 20_000_000 ? 5_000_000 : m > 5_000_000 ? 2_000_000 : 1_000_000;
		return Math.ceil(m / step) * step;
	});

	const ticks = $derived([0, maxVal * 0.25, maxVal * 0.5, maxVal * 0.75, maxVal]);

	const W = 680;
	const padL = 56;
	const padR = 16;
	const padT = 16;
	const padB = 34;
	const chartW = W - padL - padR;
	const chartH = $derived(height - padT - padB);

	const yPos = (v: number) => padT + chartH - (v / maxVal) * chartH;
	const slotW = $derived(data.length > 0 ? chartW / data.length : chartW);
	const barW = $derived(Math.min(34, Math.max(14, slotW * 0.34)));

	const activePoint = $derived(hovered !== null ? data[hovered] : null);
</script>

<div class="chart-wrap">
	<svg
		viewBox="0 0 {W} {height}"
		class="chart-svg"
		role="img"
		aria-label="Grafik arus kas bulanan"
		onmouseleave={() => (hovered = null)}
	>
		<!-- Horizontal grid lines -->
		{#each ticks as tick}
			{@const y = yPos(tick)}
			<line
				x1={padL}
				y1={y}
				x2={W - padR}
				y2={y}
				class="grid-line"
				stroke-dasharray={tick === 0 ? undefined : '3 3'}
			/>
			<text x={padL - 10} y={y + 4} text-anchor="end" class="axis-label mono">
				{tick === 0 ? '0' : compactRupiah(tick)}
			</text>
		{/each}

		<!-- Bars -->
		{#each data as d, i}
			{@const cx = padL + i * slotW + slotW / 2}
			{@const isLast = i === data.length - 1}
			{@const isHover = hovered === i}
			{@const colH = (d.collected / maxVal) * chartH}
			{@const expH = showExpenses ? (d.expenses / maxVal) * chartH : 0}
			{@const billedY = yPos(d.billed)}

			<g
				class="bar-group"
				role="presentation"
				onmouseenter={() => (hovered = i)}
			>
				<rect
					x={padL + i * slotW + 2}
					y={padT}
					width={slotW - 4}
					height={chartH}
					fill="transparent"
					class="hover-band"
					class:active={isHover}
					rx="8"
				/>

				<!-- Subtle billed target marker -->
				{#if d.billed > 0}
					<line
						x1={cx - barW * 0.8}
						x2={cx + barW * 0.8}
						y1={billedY}
						y2={billedY}
						class="billed-line"
					/>
				{/if}

				<!-- Collected income bar (accent on latest month, neutral on past) -->
				<rect
					x={showExpenses ? cx - barW - 2 : cx - barW / 2}
					y={padT + chartH - colH}
					width={showExpenses ? barW : barW}
					height={Math.max(colH, 2)}
					rx="5"
					class="bar-income"
					class:is-current={isLast}
					class:is-hover={isHover}
				/>

				<!-- Expenses bar (quiet neutral) -->
				{#if showExpenses}
					<rect
						x={cx + 2}
						y={padT + chartH - expH}
						width={Math.max(barW * 0.68, 10)}
						height={Math.max(expH, d.expenses > 0 ? 2 : 0)}
						rx="5"
						class="bar-expense"
						class:is-hover={isHover}
					/>
				{/if}

				<text
					x={cx}
					y={height - 10}
					text-anchor="middle"
					class="axis-label axis-x"
					class:is-current={isLast || isHover}
				>
					{d.label}
				</text>
			</g>
		{/each}
	</svg>

	<div class="chart-foot">
		<div class="legend">
			<span class="leg"><i class="sw sw-accent"></i>Pemasukan</span>
			{#if showExpenses}
				<span class="leg"><i class="sw sw-exp"></i>Pengeluaran</span>
			{/if}
			<span class="leg"><i class="sw-line"></i>Target tagihan</span>
		</div>
		{#if activePoint}
			<div class="tooltip-inline mono">
				<strong>{activePoint.full_label}</strong>
				<span>Masuk {rupiah(activePoint.collected)}</span>
				{#if showExpenses}
					<span>Keluar {rupiah(activePoint.expenses)}</span>
				{/if}
			</div>
		{:else if data.length > 0}
			{@const last = data[data.length - 1]}
			<div class="tooltip-inline muted mono">
				<span>Arahkan kursor untuk rincian</span>
				<span>· {last.full_label}</span>
			</div>
		{/if}
	</div>
</div>

<style>
	.chart-wrap {
		width: 100%;
	}
	.chart-svg {
		width: 100%;
		height: auto;
		display: block;
		overflow: visible;
	}
	.grid-line {
		stroke: var(--border);
		stroke-width: 1;
	}
	.axis-label {
		font-size: 11px;
		fill: var(--text-muted);
	}
	.axis-x.is-current {
		fill: var(--text);
		font-weight: 500;
	}
	.hover-band {
		transition: fill var(--dur-fast) var(--ease);
	}
	.hover-band.active {
		fill: var(--surface-hover);
		opacity: 0.65;
	}
	.bar-income {
		fill: var(--text-muted);
		opacity: 0.28;
		transition: opacity var(--dur-fast) var(--ease), fill var(--dur-fast) var(--ease);
	}
	.bar-income.is-current {
		fill: var(--accent);
		opacity: 1;
	}
	.bar-income.is-hover {
		fill: var(--accent);
		opacity: 0.92;
	}
	.bar-expense {
		fill: var(--pending);
		opacity: 0.38;
		transition: opacity var(--dur-fast) var(--ease);
	}
	.bar-expense.is-hover {
		opacity: 0.65;
	}
	.billed-line {
		stroke: var(--text-secondary);
		stroke-width: 1.5;
		stroke-dasharray: 2 2;
		opacity: 0.55;
	}
	.chart-foot {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
		flex-wrap: wrap;
		margin-top: var(--s-3);
		padding-top: var(--s-3);
		border-top: 1px solid var(--border);
		font-size: 12px;
	}
	.legend {
		display: flex;
		align-items: center;
		gap: var(--s-4);
		color: var(--text-secondary);
	}
	.leg {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.sw {
		width: 10px;
		height: 10px;
		border-radius: 3px;
		display: inline-block;
	}
	.sw-accent {
		background: var(--accent);
	}
	.sw-exp {
		background: var(--pending);
		opacity: 0.55;
	}
	.sw-line {
		width: 12px;
		height: 0;
		border-top: 2px dashed var(--text-secondary);
		opacity: 0.6;
		display: inline-block;
	}
	.tooltip-inline {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		color: var(--text);
		font-size: 12px;
	}
	.tooltip-inline.muted {
		color: var(--text-muted);
	}
	.tooltip-inline strong {
		font-weight: 500;
	}
</style>
