<script lang="ts">
	import { onMount } from 'svelte';
	import { api, downloadCsv, qs } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, methodLabel, expenseCategoryLabel, todayIso } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import CashflowChart, { type ChartPoint } from '$lib/components/CashflowChart.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type ReportSummary = {
		from: string;
		to: string;
		income_period: number;
		income_ytd: number;
		expenses_period: number;
		net_income_period: number;
		outstanding_total: number;
		overdue_total: number;
		overdue_count: number;
		occupancy: {
			total: number;
			occupied: number;
			rate_pct: number;
			properties: { id: number; name: string; total: number; occupied: number; available: number; maintenance: number; rate_pct: number }[];
		};
		monthly_income: (ChartPoint & { net: number })[];
		by_method: { method: string; count: number; amount: number }[];
		by_expense_category: { category: string; count: number; amount: number }[];
		online_summary?: {
			qris_income: number;
			bank_transfer_income: number;
			manual_income: number;
			gross_online: number;
			provider_fees_total: number;
			net_received_total: number;
			refunds_total: number;
			sandbox_test_total: number;
			succeeded_count: number;
			pending_count: number;
			failed_count: number;
		};
		tenant_history: {
			tenant_id: number;
			tenant_name: string;
			room_number: string;
			property_name: string;
			billed: number;
			paid: number;
			outstanding: number;
			last_paid_at: string | null;
		}[];
	};

	const d6 = new Date();
	d6.setMonth(d6.getMonth() - 5);
	d6.setDate(1);
	let from = $state(d6.toISOString().slice(0, 10));
	let to = $state(todayIso());
	let propertyId = $state('');
	let properties = $state<{ id: number; name: string }[]>([]);
	let data = $state<ReportSummary | null>(null);
	let loading = $state(true);

	async function load() {
		loading = true;
		try {
			data = await api<ReportSummary>('/reports/summary' + qs({ from, to, property_id: propertyId }));
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat laporan');
		} finally {
			loading = false;
		}
	}

	onMount(async () => {
		properties = await api('/properties');
		await load();
	});

	async function exportCsv(kind: string) {
		try {
			await downloadCsv('/reports/export/' + kind + qs({ from, to, property_id: propertyId }), `kosan-${kind}.csv`);
			toast.ok(`Berkas CSV ${kind} diunduh`);
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal mengunduh CSV');
		}
	}
</script>

<svelte:head>
	<title>Laporan — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Laporan keuangan</h1>
			<p class="page-sub">Pemasukan, pengeluaran, laba bersih, keterisian kamar, dan ekspor CSV</p>
		</div>
		<div class="page-actions">
			<button type="button" class="btn btn-secondary btn-sm" onclick={() => exportCsv('monthly')}>
				<Icon name="download" size={15} />
				<span>Bulanan</span>
			</button>
			<button type="button" class="btn btn-secondary btn-sm" onclick={() => exportCsv('invoices')}>
				<Icon name="download" size={15} />
				<span>Tagihan</span>
			</button>
			<button type="button" class="btn btn-secondary btn-sm" onclick={() => exportCsv('payments')}>
				<Icon name="download" size={15} />
				<span>Pembayaran</span>
			</button>
			<button type="button" class="btn btn-secondary btn-sm" onclick={() => exportCsv('expenses')}>
				<Icon name="download" size={15} />
				<span>Pengeluaran</span>
			</button>
		</div>
	</div>

	<div class="toolbar">
		<div class="toolbar-group">
			<input type="date" class="input" style="width:154px;height:36px" bind:value={from} onchange={load} />
			<span class="muted">s.d.</span>
			<input type="date" class="input" style="width:154px;height:36px" bind:value={to} onchange={load} />
			<select class="select" style="width:200px;height:36px" bind:value={propertyId} onchange={load}>
				<option value="">Semua properti</option>
				{#each properties as pr}
					<option value={String(pr.id)}>{pr.name}</option>
				{/each}
			</select>
		</div>
	</div>

	{#if loading}
		<Skeleton height="320px" radius="14px" />
	{:else if data}
		<div class="kpi-grid">
			<div class="glass-panel kpi-hero">
				<span class="muted">Pemasukan periode</span>
				<strong class="mono">{rupiah(data.income_period)}</strong>
				<span class="muted" style="font-size:12px">Tahun berjalan: <span class="mono">{rupiah(data.income_ytd)}</span></span>
			</div>
			<div class="card kpi">
				<span class="muted">Pengeluaran</span>
				<strong class="mono">{rupiah(data.expenses_period)}</strong>
				<span class="muted" style="font-size:12px">Laba bersih <span class="mono">{rupiah(data.net_income_period)}</span></span>
			</div>
			<div class="card kpi">
				<span class="muted">Piutang aktif</span>
				<strong class="mono">{rupiah(data.outstanding_total)}</strong>
				<span class="muted" style="font-size:12px">{data.overdue_count} terlambat ({rupiah(data.overdue_total)})</span>
			</div>
			<div class="card kpi">
				<span class="muted">Okupansi kamar</span>
				<strong class="num">{data.occupancy.rate_pct}%</strong>
				<span class="muted" style="font-size:12px">{data.occupancy.occupied}/{data.occupancy.total} kamar terisi</span>
			</div>
		</div>

		<section class="rep-split">
			<div class="card">
				<h2 style="margin-bottom:var(--s-4)">Tren bulanan</h2>
				<CashflowChart data={data.monthly_income} height={250} />
			</div>

			<div class="card">
				<h2 style="margin-bottom:var(--s-4)">Metode pembayaran</h2>
				{#if data.by_method.length === 0}
					<p class="muted" style="font-size:13px">Belum ada transaksi pada rentang ini.</p>
				{:else}
					<div class="bar-list">
						{#each data.by_method as m}
							{@const pct = data.income_period > 0 ? Math.round((m.amount / data.income_period) * 100) : 0}
							<div class="bl-item">
								<div class="bl-top">
									<span>{methodLabel(m.method)} <span class="muted">({m.count})</span></span>
									<span class="mono">{rupiah(m.amount)}</span>
								</div>
								<div class="bl-track"><div class="bl-fill" style="width:{pct}%"></div></div>
							</div>
						{/each}
					</div>
				{/if}

				<h3 style="margin: var(--s-6) 0 var(--s-3)">Kategori pengeluaran</h3>
				{#if data.by_expense_category.length === 0}
					<p class="muted" style="font-size:13px">Belum ada pengeluaran.</p>
				{:else}
					<div class="bar-list">
						{#each data.by_expense_category as ec}
							{@const pct = data.expenses_period > 0 ? Math.round((ec.amount / data.expenses_period) * 100) : 0}
							<div class="bl-item">
								<div class="bl-top">
									<span>{expenseCategoryLabel(ec.category)}</span>
									<span class="mono">{rupiah(ec.amount)}</span>
								</div>
								<div class="bl-track"><div class="bl-fill fill-exp" style="width:{pct}%"></div></div>
							</div>
						{/each}
					</div>
				{/if}
			</div>
		</section>

		{#if data.online_summary}
			<section class="card" style="margin-top:var(--s-5)">
				<div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:var(--s-4);flex-wrap:wrap;gap:8px">
					<h2>Ringkasan pembayaran online & manual</h2>
					{#if data.online_summary.sandbox_test_total > 0}
						<span class="mono" style="font-size:12px;color:var(--pending);background:var(--pending-soft);padding:3px 8px;border-radius:6px">
							Mode sandbox: {rupiah(data.online_summary.sandbox_test_total)}
						</span>
					{/if}
				</div>
				<div class="on-grid">
					<div class="on-cell"><span class="muted">QRIS Dinamis</span><strong class="mono">{rupiah(data.online_summary.qris_income)}</strong></div>
					<div class="on-cell"><span class="muted">Virtual Account</span><strong class="mono">{rupiah(data.online_summary.bank_transfer_income)}</strong></div>
					<div class="on-cell"><span class="muted">Manual / Tunai</span><strong class="mono">{rupiah(data.online_summary.manual_income)}</strong></div>
					<div class="on-cell"><span class="muted">Biaya provider</span><strong class="mono">{rupiah(data.online_summary.provider_fees_total)}</strong></div>
					<div class="on-cell"><span class="muted">Refund</span><strong class="mono">{rupiah(data.online_summary.refunds_total)}</strong></div>
					<div class="on-cell"><span class="muted">Bersih online</span><strong class="mono">{rupiah(data.online_summary.net_received_total)}</strong></div>
				</div>
			</section>
		{/if}

		<section class="card-flush" style="margin-top:var(--s-5)">
			<div class="panel-head">
				<h2>Ringkasan per penyewa</h2>
				<button type="button" class="btn btn-secondary btn-sm" onclick={() => exportCsv('tenants')}>
					<Icon name="download" size={14} />
					<span>CSV penyewa</span>
				</button>
			</div>
			<div class="table-wrap">
				<table class="data">
					<thead>
						<tr>
							<th>Penyewa</th>
							<th>Kamar</th>
							<th>Properti</th>
							<th class="text-right">Ditagih</th>
							<th class="text-right">Terbayar</th>
							<th class="text-right">Sisa</th>
							<th>Bayar terakhir</th>
						</tr>
					</thead>
					<tbody>
						{#each data.tenant_history as th}
							<tr>
								<td><a href="/penyewa/{th.tenant_id}" style="font-weight:500">{th.tenant_name}</a></td>
								<td><RoomTag number={th.room_number} /></td>
								<td class="secondary">{th.property_name}</td>
								<td class="text-right mono">{rupiah(th.billed)}</td>
								<td class="text-right mono">{rupiah(th.paid)}</td>
								<td class="text-right mono" style="font-weight:500">{rupiah(th.outstanding)}</td>
								<td class="secondary">{dateId(th.last_paid_at)}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</section>
	{/if}
</div>

<style>
	.kpi-grid { display: grid; grid-template-columns: 1.3fr 1fr 1fr 1fr; gap: var(--s-4); margin-bottom: var(--s-5); }
	.kpi-hero, .kpi { padding: var(--s-5); display: flex; flex-direction: column; gap: 6px; font-size: 13px; }
	.kpi-hero strong { font-size: 28px; font-weight: 500; color: var(--accent-ink); }
	.kpi strong { font-size: 24px; font-weight: 500; }
	.rep-split { display: grid; grid-template-columns: 1.6fr 1fr; gap: var(--s-4); }
	.bar-list { display: flex; flex-direction: column; gap: var(--s-3); }
	.bl-top { display: flex; justify-content: space-between; font-size: 13px; margin-bottom: 5px; }
	.bl-track { height: 6px; background: var(--bg-subtle); border-radius: 99px; overflow: hidden; }
	.bl-fill { height: 100%; background: var(--accent); border-radius: 99px; }
	.fill-exp { background: var(--pending); opacity: 0.7; }
	.panel-head { display: flex; align-items: center; justify-content: space-between; padding: var(--s-4) var(--s-5); border-bottom: 1px solid var(--border); }
	.on-grid { display: grid; grid-template-columns: repeat(6, minmax(0, 1fr)); gap: var(--s-3); }
	.on-cell { display: flex; flex-direction: column; gap: 4px; padding: var(--s-3); background: var(--bg); border: 1px solid var(--border); border-radius: var(--r-md); font-size: 12px; }
	.on-cell strong { font-size: 16px; font-weight: 500; }
	@media (max-width: 1024px) {
		.on-grid { grid-template-columns: repeat(2, 1fr); }
		.kpi-grid { grid-template-columns: repeat(2, 1fr); }
		.rep-split { grid-template-columns: 1fr; }
	}
	@media (max-width: 560px) {
		.kpi-grid { grid-template-columns: 1fr; }
	}
</style>
