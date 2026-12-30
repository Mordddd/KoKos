<script lang="ts">
	import { onMount } from 'svelte';
	import { api } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, periodId, methodLabel } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type PortalData = {
		tenant: { id: number; name: string; phone: string | null; email: string | null };
		room: {
			room_number: string;
			floor: number;
			property_name: string;
			property_address: string | null;
			rent_amount: number;
			start_date: string;
			due_day: number;
		} | null;
		organization: { name: string; phone: string | null; payment_info: string | null };
		summary: { outstanding: number; overdue_count: number; total_paid: number };
		current_invoices: { id: number; number: string; period: string; due_date: string; total: number; paid: number; state: string }[];
		past_invoices: { id: number; number: string; period: string; due_date: string; total: number; paid: number; state: string }[];
		payments: { id: number; receipt_number: string; invoice_id: number; invoice_number: string; period: string; amount: number; paid_at: string; method: string }[];
		proofs: { id: number; invoice_id: number; invoice_number: string; original_name: string; claimed_amount: number | null; status: string; review_note: string | null; created_at: string }[];
	};

	let data = $state<PortalData | null>(null);
	let loading = $state(true);

	async function load() {
		loading = true;
		try {
			data = await api<PortalData>('/portal');
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat portal penyewa');
		} finally {
			loading = false;
		}
	}

	onMount(load);
</script>

<svelte:head>
	<title>Portal penyewa — Kosan</title>
</svelte:head>

<div class="enter">
	{#if loading}
		<Skeleton height="180px" radius="14px" />
	{:else if data}
		<div class="page-head">
			<div>
				<h1>{data.tenant.name}</h1>
				<p class="page-sub">
					{#if data.room}
						{data.room.property_name} · Kamar {data.room.room_number} (Lantai {data.room.floor})
					{:else}
						{data.organization.name}
					{/if}
				</p>
			</div>
			{#if data.room}
				<RoomTag number={data.room.room_number} status="occupied" />
			{/if}
		</div>

		<!-- Hero summary -->
		<div class="p-hero">
			<div class="glass-panel p-balance">
				<span class="muted" style="font-size:13px">Sisa tagihan aktif</span>
				<strong class="mono">{rupiah(data.summary.outstanding)}</strong>
				{#if data.summary.overdue_count > 0}
					<span style="color:var(--overdue);font-size:13px">{data.summary.overdue_count} tagihan melewati jatuh tempo</span>
				{:else if data.summary.outstanding === 0}
					<span style="color:var(--paid);font-size:13px">Semua tagihan sudah lunas</span>
				{:else}
					<span class="muted" style="font-size:13px">Silakan selesaikan sebelum tanggal jatuh tempo</span>
				{/if}
			</div>

			{#if data.organization.payment_info}
				<div class="card p-payinfo">
					<div class="muted" style="font-size:12px;margin-bottom:6px">Instruksi pembayaran</div>
					<pre>{data.organization.payment_info}</pre>
					{#if data.organization.phone}
						<div class="muted" style="font-size:12px;margin-top:8px">Pengelola: <span class="mono">{data.organization.phone}</span></div>
					{/if}
				</div>
			{/if}
		</div>

		<!-- Current unpaid invoices -->
		<section style="margin-top: var(--s-6)">
			<h2 style="margin-bottom: var(--s-3)">Tagihan berjalan</h2>
			{#if data.current_invoices.length === 0}
				<div class="card"><EmptyState icon="bill" title="Tidak ada tagihan aktif" description="Semua tagihan periode berjalan sudah selesai." /></div>
			{:else}
				<div class="inv-cards">
					{#each data.current_invoices as inv}
						{@const rem = Math.max(0, inv.total - inv.paid)}
						<a href="/portal/tagihan/{inv.id}" class="card inv-card">
							<div class="ic-top">
								<div>
									<div style="font-weight:500;font-size:16px">{periodId(inv.period)}</div>
									<div class="mono muted" style="font-size:12px">{inv.number}</div>
								</div>
								<StatusBadge status={inv.state} />
							</div>
							<div class="ic-mid">
								<span class="muted" style="font-size:13px">Jatuh tempo {dateId(inv.due_date)}</span>
								<strong class="mono" style="font-size:20px;font-weight:500">{rupiah(rem)}</strong>
							</div>
							<div class="ic-foot">
								<span class="secondary" style="font-size:13px">Lihat rincian & unggah bukti</span>
								<Icon name="arrowRight" size={16} />
							</div>
						</a>
					{/each}
				</div>
			{/if}
		</section>

		<!-- Payment history & past invoices -->
		<div class="p-split">
			<section class="card-flush">
				<div class="panel-head"><h2>Riwayat pembayaran</h2></div>
				{#if data.payments.length === 0}
					<p class="muted" style="padding: var(--s-5);font-size:13px">Belum ada pembayaran tercatat.</p>
				{:else}
					<div class="table-wrap">
						<table class="data">
							<thead><tr><th>Kuitansi</th><th>Tanggal</th><th>Metode</th><th class="text-right">Nominal</th></tr></thead>
							<tbody>
								{#each data.payments as p}
									<tr>
										<td style="white-space:nowrap"><a href="/portal/tagihan/{p.invoice_id}" class="mono row-link">{p.receipt_number}</a></td>
										<td style="white-space:nowrap">{dateId(p.paid_at)}</td>
										<td style="white-space:nowrap">{methodLabel(p.method)}</td>
										<td class="text-right mono" style="white-space:nowrap">{rupiah(p.amount)}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
				{/if}
			</section>

			<section class="card-flush">
				<div class="panel-head"><h2>Tagihan sebelumnya</h2></div>
				{#if data.past_invoices.length === 0}
					<p class="muted" style="padding: var(--s-5);font-size:13px">Belum ada tagihan lunas sebelumnya.</p>
				{:else}
					<div class="table-wrap">
						<table class="data">
							<thead><tr><th>Periode</th><th class="text-right">Total</th><th>Status</th></tr></thead>
							<tbody>
								{#each data.past_invoices as inv}
									<tr>
										<td><a href="/portal/tagihan/{inv.id}" class="row-link">{periodId(inv.period)}</a></td>
										<td class="text-right mono">{rupiah(inv.total)}</td>
										<td><StatusBadge status={inv.state} /></td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
				{/if}
			</section>
		</div>
	{/if}
</div>

<style>
	.p-hero { display: grid; grid-template-columns: 1.3fr 1fr; gap: var(--s-4); }
	.p-balance { padding: var(--s-6); display: flex; flex-direction: column; gap: 6px; }
	.p-balance strong { font-size: 34px; font-weight: 500; color: var(--accent-ink); line-height: 1.1; }
	.p-payinfo pre { margin: 0; font-family: var(--font-mono); font-size: 13px; white-space: pre-wrap; color: var(--text); }
	.inv-cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: var(--s-4); }
	.inv-card { display: flex; flex-direction: column; gap: var(--s-4); transition: border-color var(--dur-fast) var(--ease); }
	.inv-card:hover { border-color: var(--accent); }
	.ic-top, .ic-mid, .ic-foot { display: flex; align-items: center; justify-content: space-between; gap: var(--s-2); }
	.ic-foot { padding-top: var(--s-3); border-top: 1px solid var(--border); color: var(--accent-ink); }
	.p-split { display: grid; grid-template-columns: 1.5fr 1fr; gap: var(--s-4); margin-top: var(--s-6); align-items: start; }
	.panel-head { padding: var(--s-4) var(--s-5); border-bottom: 1px solid var(--border); }
	.row-link { font-weight: 500; }
	.row-link:hover { color: var(--accent-ink); text-decoration: underline; }
	@media (max-width: 768px) {
		.p-hero, .p-split { grid-template-columns: 1fr; }
	}
</style>
