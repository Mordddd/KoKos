<script lang="ts">
	import { onMount } from 'svelte';
	import { api } from '$lib/api';
	import { rupiah, dateId, methodLabel, dateTimeId } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import CountUp from '$lib/components/CountUp.svelte';
	import CashflowChart, { type ChartPoint } from '$lib/components/CashflowChart.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';

	type DashboardData = {
		period: string;
		period_label: string;
		metrics: {
			collected_this_month: number;
			collected_prev_month: number;
			expenses_this_month: number;
			outstanding_total: number;
			overdue_count: number;
			overdue_amount: number;
			rooms_occupied: number;
			rooms_available: number;
			rooms_maintenance: number;
			rooms_total: number;
			active_tenants: number;
			pending_proofs: number;
		};
		monthly_series: ChartPoint[];
		status_breakdown: Record<string, { count: number; amount: number }>;
		recent_payments: {
			id: number;
			receipt_number: string;
			invoice_id: number;
			tenant_name: string;
			room_number: string;
			property_name: string;
			amount: number;
			paid_at: string;
			method: string;
		}[];
		upcoming_deadlines: {
			id: number;
			number: string;
			tenant_name: string;
			room_number: string;
			property_name: string;
			period: string;
			due_date: string;
			total: number;
			paid: number;
			state: string;
		}[];
		recent_activity: {
			id: number;
			action: string;
			entity: string;
			entity_id: number | null;
			detail: string;
			user_name: string | null;
			created_at: string;
		}[];
	};

	let data = $state<DashboardData | null>(null);
	let loading = $state(true);
	let errorMsg = $state('');

	async function load() {
		loading = true;
		errorMsg = '';
		try {
			data = await api<DashboardData>('/dashboard');
		} catch (e: unknown) {
			errorMsg = e instanceof Error ? e.message : 'Gagal memuat ringkasan';
		} finally {
			loading = false;
		}
	}

	onMount(load);

	const deltaPct = $derived.by(() => {
		if (!data) return null;
		const cur = data.metrics.collected_this_month;
		const prev = data.metrics.collected_prev_month;
		if (prev <= 0) return null;
		return Math.round(((cur - prev) / prev) * 100);
	});

	const occPct = $derived.by(() => {
		if (!data || data.metrics.rooms_total === 0) return 0;
		return Math.round((data.metrics.rooms_occupied / data.metrics.rooms_total) * 100);
	});

	const statusTotal = $derived.by(() => {
		if (!data) return 0;
		return Object.values(data.status_breakdown).reduce((a, b) => a + b.count, 0);
	});

	const statusRows = [
		{ key: 'paid', label: 'Lunas', color: 'var(--paid)' },
		{ key: 'partial', label: 'Dibayar sebagian', color: 'var(--pending)' },
		{ key: 'unpaid', label: 'Belum dibayar', color: 'var(--text-muted)' },
		{ key: 'overdue', label: 'Terlambat', color: 'var(--overdue)' },
		{ key: 'draft', label: 'Draf', color: 'var(--border-strong)' }
	];
</script>

<svelte:head>
	<title>Ringkasan — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Ringkasan{data ? ` · ${data.period_label}` : ''}</h1>
			<p class="page-sub">Posisi kas masuk, tagihan berjalan, dan keterisian kamar seluruh properti</p>
		</div>
		<div class="page-actions">
			<a href="/pembayaran?tab=proofs" class="btn btn-secondary">
				<Icon name="wallet" size={16} />
				<span>Verifikasi bukti{data && data.metrics.pending_proofs > 0 ? ` (${data.metrics.pending_proofs})` : ''}</span>
			</a>
			<a href="/tagihan?new=1" class="btn btn-primary">
				<Icon name="plus" size={16} />
				<span>Buat tagihan</span>
			</a>
		</div>
	</div>

	{#if loading}
		<div class="metrics-grid">
			<Skeleton height="128px" radius="14px" />
			<Skeleton height="128px" radius="14px" />
			<Skeleton height="128px" radius="14px" />
			<Skeleton height="128px" radius="14px" />
		</div>
		<div class="main-split" style="margin-top: var(--s-5)">
			<Skeleton height="320px" radius="14px" />
			<Skeleton height="320px" radius="14px" />
		</div>
	{:else if errorMsg}
		<div class="callout callout-error">
			<Icon name="danger" size={18} />
			<span>{errorMsg}</span>
			<button type="button" class="btn btn-secondary btn-sm" onclick={load}>Coba lagi</button>
		</div>
	{:else if data}
		<!-- Asymmetrical KPI strip: one glass hero panel + 3 quiet solid stat cards -->
		<section class="metrics-grid" aria-label="Ringkasan angka utama">
			<div class="metric-hero glass-panel">
				<div class="metric-label">Kas masuk bulan ini</div>
				<div class="metric-val hero-val">
					<CountUp value={data.metrics.collected_this_month} format={rupiah} />
				</div>
				<div class="metric-meta">
					{#if deltaPct !== null}
						<span class={deltaPct >= 0 ? 'tone-ok' : 'tone-bad'}>
							{deltaPct >= 0 ? '+' : ''}{deltaPct}% dibanding bulan lalu
						</span>
					{:else}
						<span class="muted">Pengeluaran {rupiah(data.metrics.expenses_this_month)}</span>
					{/if}
				</div>
			</div>

			<a href="/tagihan?status=open" class="metric-card card">
				<div class="metric-label">Belum tertagih</div>
				<div class="metric-val num">{rupiah(data.metrics.outstanding_total)}</div>
				<div class="metric-meta">
					{#if data.metrics.overdue_count > 0}
						<span class="tone-bad">{data.metrics.overdue_count} tagihan terlambat</span>
					{:else}
						<span class="muted">Tidak ada tagihan terlambat</span>
					{/if}
				</div>
			</a>

			<a href="/kamar" class="metric-card card">
				<div class="metric-label">Keterisian kamar</div>
				<div class="metric-val num">
					{data.metrics.rooms_occupied}<span class="val-den">/{data.metrics.rooms_total}</span>
				</div>
				<div class="metric-meta muted">
					{occPct}% terisi · {data.metrics.rooms_available} tersedia
				</div>
			</a>

			<a href="/penyewa" class="metric-card card">
				<div class="metric-label">Penyewa aktif</div>
				<div class="metric-val num">{data.metrics.active_tenants}</div>
				<div class="metric-meta muted">
					{#if data.metrics.rooms_maintenance > 0}
						{data.metrics.rooms_maintenance} kamar perbaikan
					{:else}
						Semua kamar siap pakai
					{/if}
				</div>
			</a>
		</section>

		<!-- Main chart (wide) + Payment status breakdown (narrow) -->
		<section class="main-split">
			<div class="card">
				<div class="card-head">
					<div>
						<h2>Arus kas enam bulan terakhir</h2>
						<p class="muted card-sub">Perbandingan uang masuk, pengeluaran, dan target tagihan</p>
					</div>
					<a href="/laporan" class="link-more">Lihat laporan</a>
				</div>
				<CashflowChart data={data.monthly_series} height={248} />
			</div>

			<div class="card">
				<div class="card-head">
					<div>
						<h2>Status tagihan</h2>
						<p class="muted card-sub">Periode {data.period_label}</p>
					</div>
					<span class="mono muted count-pill">{statusTotal}</span>
				</div>

				{#if statusTotal === 0}
					<EmptyState icon="bill" title="Belum ada tagihan periode ini" />
				{:else}
					<div class="status-list">
						{#each statusRows as row}
							{@const info = data.status_breakdown[row.key] ?? { count: 0, amount: 0 }}
							{@const pct = statusTotal > 0 ? Math.round((info.count / statusTotal) * 100) : 0}
							<a href="/tagihan?status={row.key}" class="status-item">
								<div class="si-top">
									<span class="si-label">
										<span class="si-dot" style="background:{row.color}"></span>
										{row.label}
									</span>
									<span class="si-num mono">{info.count}</span>
								</div>
								<div class="si-track">
									<div class="si-fill" style="width:{pct}%;background:{row.color}"></div>
								</div>
								<div class="si-amt mono muted">{rupiah(info.amount)}</div>
							</a>
						{/each}
					</div>
				{/if}
			</div>
		</section>

		<!-- Deadlines + Recent payments -->
		<section class="lower-grid">
			<div class="card-flush">
				<div class="panel-head">
					<h2>Jatuh tempo terdekat</h2>
					<a href="/notifikasi?tab=reminders" class="link-more">Siapkan pengingat</a>
				</div>
				{#if data.upcoming_deadlines.length === 0}
					<EmptyState icon="bill" title="Semua tagihan sudah lunas" description="Tidak ada tagihan aktif yang menunggu pembayaran." />
				{:else}
					<div class="list-rows">
						{#each data.upcoming_deadlines as inv}
							<a href="/tagihan/{inv.id}" class="list-row">
								<div class="lr-left">
									<RoomTag number={inv.room_number} />
									<div class="lr-info">
										<div class="lr-title truncate">{inv.tenant_name}</div>
										<div class="lr-sub">{inv.property_name} · {dateId(inv.due_date)}</div>
									</div>
								</div>
								<div class="lr-right">
									<div class="lr-amt mono">{rupiah(inv.total - inv.paid)}</div>
									<StatusBadge status={inv.state} />
								</div>
							</a>
						{/each}
					</div>
				{/if}
			</div>

			<div class="card-flush">
				<div class="panel-head">
					<h2>Pembayaran terbaru</h2>
					<a href="/pembayaran" class="link-more">Semua kuitansi</a>
				</div>
				{#if data.recent_payments.length === 0}
					<EmptyState icon="wallet" title="Belum ada pembayaran" />
				{:else}
					<div class="list-rows">
						{#each data.recent_payments as pay}
							<a href="/pembayaran/{pay.id}" class="list-row">
								<div class="lr-left">
									<RoomTag number={pay.room_number} />
									<div class="lr-info">
										<div class="lr-title truncate">{pay.tenant_name}</div>
										<div class="lr-sub">{methodLabel(pay.method)} · {dateId(pay.paid_at)}</div>
									</div>
								</div>
								<div class="lr-right">
									<div class="lr-amt mono tone-ok">+{rupiah(pay.amount)}</div>
									<div class="lr-sub mono">{pay.receipt_number}</div>
								</div>
							</a>
						{/each}
					</div>
				{/if}
			</div>
		</section>

		<!-- Recent activity -->
		{#if data.recent_activity.length > 0}
			<section class="card" style="margin-top: var(--s-5)">
				<div class="card-head">
					<h2>Aktivitas terbaru</h2>
					<a href="/notifikasi?tab=activity" class="link-more">Log lengkap</a>
				</div>
				<div class="act-list">
					{#each data.recent_activity as act}
						<div class="act-row">
							<span class="act-dot" aria-hidden="true"></span>
							<span class="act-detail">{act.detail}</span>
							<span class="act-meta muted">
								{act.user_name ?? 'Sistem'} · {dateTimeId(act.created_at)}
							</span>
						</div>
					{/each}
				</div>
			</section>
		{/if}
	{/if}
</div>

<style>
	.metrics-grid {
		display: grid;
		grid-template-columns: 1.45fr 1fr 1fr 1fr;
		gap: var(--s-4);
	}
	.metric-hero {
		padding: var(--s-5);
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		gap: var(--s-2);
	}
	.metric-card {
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		gap: var(--s-2);
		transition: border-color var(--dur-fast) var(--ease), background-color var(--dur-fast) var(--ease);
	}
	.metric-card:hover {
		border-color: var(--border-strong);
		background: var(--surface-hover);
	}
	.metric-label {
		font-size: 13px;
		color: var(--text-secondary);
		font-weight: 500;
	}
	.metric-val {
		font-size: 26px;
		font-weight: 500;
		line-height: 1.1;
		letter-spacing: -0.02em;
		color: var(--text);
	}
	.hero-val {
		font-size: 32px;
		color: var(--accent-ink);
	}
	.val-den {
		font-size: 18px;
		color: var(--text-muted);
		font-weight: 400;
	}
	.metric-meta {
		font-size: 12px;
	}
	.tone-ok {
		color: var(--paid);
	}
	.tone-bad {
		color: var(--overdue);
	}

	.main-split {
		display: grid;
		grid-template-columns: 1.7fr 1fr;
		gap: var(--s-4);
		margin-top: var(--s-5);
	}
	.card-head {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--s-3);
		margin-bottom: var(--s-4);
	}
	.card-sub {
		font-size: 12px;
		margin-top: 2px;
	}
	.count-pill {
		font-size: 12px;
		padding: 2px 8px;
		background: var(--bg-subtle);
		border-radius: 6px;
	}
	.link-more {
		font-size: 13px;
		font-weight: 500;
		color: var(--accent-ink);
		white-space: nowrap;
	}
	.link-more:hover {
		text-decoration: underline;
	}

	.status-list {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
	}
	.status-item {
		display: flex;
		flex-direction: column;
		gap: 5px;
		padding: 6px 8px;
		margin: 0 -8px;
		border-radius: 8px;
		transition: background-color var(--dur-fast) var(--ease);
	}
	.status-item:hover {
		background: var(--surface-hover);
	}
	.si-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		font-size: 13px;
	}
	.si-label {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		color: var(--text);
	}
	.si-dot {
		width: 7px;
		height: 7px;
		border-radius: 999px;
	}
	.si-num {
		font-size: 13px;
		font-weight: 500;
	}
	.si-track {
		height: 5px;
		border-radius: 99px;
		background: var(--bg-subtle);
		overflow: hidden;
	}
	.si-fill {
		height: 100%;
		border-radius: 99px;
	}
	.si-amt {
		font-size: 11px;
	}

	.lower-grid {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--s-4);
		margin-top: var(--s-5);
	}
	.panel-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: var(--s-4) var(--s-5);
		border-bottom: 1px solid var(--border);
	}
	.list-rows {
		display: flex;
		flex-direction: column;
	}
	.list-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
		padding: var(--s-3) var(--s-5);
		border-bottom: 1px solid var(--border);
		transition: background-color var(--dur-fast) var(--ease);
	}
	.list-row:last-child {
		border-bottom: 0;
	}
	.list-row:hover {
		background: var(--surface-hover);
	}
	.lr-left {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		min-width: 0;
	}
	.lr-info {
		min-width: 0;
	}
	.lr-title {
		font-size: 14px;
		font-weight: 500;
	}
	.lr-sub {
		font-size: 12px;
		color: var(--text-muted);
	}
	.lr-right {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
		gap: 4px;
		flex-shrink: 0;
	}
	.lr-amt {
		font-size: 14px;
		font-weight: 500;
	}

	.act-list {
		display: flex;
		flex-direction: column;
	}
	.act-row {
		display: grid;
		grid-template-columns: 10px 1fr auto;
		align-items: center;
		gap: var(--s-3);
		padding: var(--s-2) 0;
		border-bottom: 1px solid var(--border);
		font-size: 13px;
	}
	.act-row:last-child {
		border-bottom: 0;
	}
	.act-dot {
		width: 6px;
		height: 6px;
		border-radius: 999px;
		background: var(--text-muted);
		opacity: 0.45;
	}
	.act-meta {
		font-size: 12px;
		white-space: nowrap;
	}

	@media (max-width: 1120px) {
		.metrics-grid {
			grid-template-columns: repeat(2, 1fr);
		}
		.main-split {
			grid-template-columns: 1fr;
		}
	}
	@media (max-width: 768px) {
		.lower-grid {
			grid-template-columns: 1fr;
		}
		.act-row {
			grid-template-columns: 10px 1fr;
		}
		.act-meta {
			grid-column: 2;
		}
	}
	@media (max-width: 520px) {
		.metrics-grid {
			grid-template-columns: 1fr;
		}
	}
</style>
