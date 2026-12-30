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

	type PaymentMethods = {
		is_sandbox: boolean;
		enable_qris: boolean;
		enable_bank_transfer: boolean;
		enable_manual_transfer: boolean;
		supported_banks: { code: string; name: string }[];
		manual_transfer: { bank_name: string | null; account_holder: string | null; account_number: string | null };
	};

	let data = $state<PortalData | null>(null);
	let methods = $state<PaymentMethods | null>(null);
	let loading = $state(true);

	async function load() {
		loading = true;
		try {
			const [portalRes, metRes] = await Promise.all([
				api<PortalData>('/portal'),
				api<PaymentMethods>('/payments/methods').catch(() => null)
			]);
			data = portalRes;
			methods = metRes;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat portal penyewa');
		} finally {
			loading = false;
		}
	}

	onMount(load);

	const firstOpenInvoice = $derived(data?.current_invoices[0] ?? null);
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
				<div class="pb-top">
					<span class="muted" style="font-size:13px">Sisa tagihan aktif</span>
					{#if methods?.is_sandbox}
						<span class="sandbox-chip mono">Mode Sandbox</span>
					{/if}
				</div>
				<strong class="mono">{rupiah(data.summary.outstanding)}</strong>
				{#if data.summary.overdue_count > 0}
					<span style="color:var(--overdue);font-size:13px">{data.summary.overdue_count} tagihan melewati jatuh tempo</span>
				{:else if data.summary.outstanding === 0}
					<span style="color:var(--paid);font-size:13px">Semua tagihan sudah dibayar</span>
				{:else}
					<span class="muted" style="font-size:13px">Silakan selesaikan sebelum tanggal jatuh tempo</span>
				{/if}

				{#if firstOpenInvoice && data.summary.outstanding > 0}
					<div class="pb-cta-row">
						<a href="/portal/bayar/{firstOpenInvoice.id}" class="btn btn-primary">
							<Icon name="wallet" size={16} />
							<span>Bayar Sekarang</span>
						</a>
						<a href="/portal/tagihan/{firstOpenInvoice.id}" class="btn btn-secondary">
							Lihat rincian
						</a>
					</div>
				{/if}
			</div>

			<div class="card p-methods">
				<div class="muted" style="font-size:12px;margin-bottom:10px">Pembayaran langsung di web</div>
				<div class="pm-list">
					{#if !methods || methods.enable_qris}
						<div class="pm-item">
							<span class="pm-ico"><Icon name="grid" size={16} /></span>
							<div>
								<div class="pm-title">QRIS Dinamis</div>
								<div class="muted pm-sub">Nominal otomatis sesuai tagihan, status langsung terupdate</div>
							</div>
						</div>
					{/if}
					{#if !methods || methods.enable_bank_transfer}
						<div class="pm-item">
							<span class="pm-ico"><Icon name="card" size={16} /></span>
							<div>
								<div class="pm-title">Transfer Bank (Virtual Account)</div>
								<div class="muted pm-sub">
									{#if methods?.supported_banks?.length}
										{methods.supported_banks.map((b) => b.code.toUpperCase()).join(', ')}
									{:else}
										Verifikasi otomatis tanpa unggah bukti
									{/if}
								</div>
							</div>
						</div>
					{/if}
					{#if !methods || methods.enable_manual_transfer}
						<div class="pm-item">
							<span class="pm-ico"><Icon name="banknote" size={16} /></span>
							<div>
								<div class="pm-title">Transfer Manual</div>
								<div class="muted pm-sub">
									{#if methods?.manual_transfer.bank_name && methods?.manual_transfer.account_number}
										{methods.manual_transfer.bank_name} <span class="mono">{methods.manual_transfer.account_number}</span> · verifikasi pengelola
									{:else}
										Upload bukti transfer untuk dicek pengelola
									{/if}
								</div>
							</div>
						</div>
					{/if}
				</div>
				{#if data.organization.phone}
					<div class="muted" style="font-size:12px;margin-top:10px;padding-top:8px;border-top:1px solid var(--border)">
						Bantuan pengelola: <span class="mono">{data.organization.phone}</span>
					</div>
				{/if}
			</div>
		</div>

		<!-- Current unpaid invoices -->
		<section style="margin-top: var(--s-6)">
			<h2 style="margin-bottom: var(--s-3)">Tagihan berjalan</h2>
			{#if data.current_invoices.length === 0}
				<div class="card"><EmptyState icon="check" title="Semua tagihan sudah dibayar" description="Tidak ada tagihan periode berjalan yang menunggu pembayaran." /></div>
			{:else}
				<div class="inv-cards">
					{#each data.current_invoices as inv}
						{@const rem = Math.max(0, inv.total - inv.paid)}
						<div class="card inv-card">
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
							<div class="ic-actions">
								<a href="/portal/tagihan/{inv.id}" class="btn btn-secondary btn-sm">Rincian</a>
								<a href="/portal/bayar/{inv.id}" class="btn btn-primary btn-sm">
									<Icon name="wallet" size={14} />
									<span>Bayar Sekarang</span>
								</a>
							</div>
						</div>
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
	.p-hero { display: grid; grid-template-columns: 1.25fr 1fr; gap: var(--s-4); align-items: stretch; }
	.p-balance { padding: var(--s-6); display: flex; flex-direction: column; gap: 6px; justify-content: center; }
	.pb-top { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
	.sandbox-chip { font-size: 10px; font-weight: 500; padding: 2px 7px; border-radius: 5px; background: var(--pending-soft); color: var(--pending); border: 1px solid rgba(141, 90, 18, 0.25); }
	.p-balance strong { font-size: 34px; font-weight: 500; color: var(--accent-ink); line-height: 1.1; }
	.pb-cta-row { display: flex; align-items: center; gap: 10px; margin-top: var(--s-4); flex-wrap: wrap; }

	.p-methods { display: flex; flex-direction: column; justify-content: center; }
	.pm-list { display: flex; flex-direction: column; gap: 10px; }
	.pm-item { display: flex; align-items: flex-start; gap: 10px; }
	.pm-ico { width: 30px; height: 30px; border-radius: 8px; background: var(--bg-subtle); color: var(--accent-ink); display: flex; align-items: center; justify-content: center; flex-shrink: 0; }
	.pm-title { font-size: 13px; font-weight: 500; color: var(--text); }
	.pm-sub { font-size: 12px; line-height: 1.35; }

	.inv-cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(320px, 1fr)); gap: var(--s-4); }
	.inv-card { display: flex; flex-direction: column; gap: var(--s-4); }
	.ic-top, .ic-mid { display: flex; align-items: center; justify-content: space-between; gap: var(--s-2); }
	.ic-actions { display: grid; grid-template-columns: 1fr 1.5fr; gap: 8px; padding-top: var(--s-3); border-top: 1px solid var(--border); }
	.p-split { display: grid; grid-template-columns: 1.5fr 1fr; gap: var(--s-4); margin-top: var(--s-6); align-items: start; }
	.panel-head { padding: var(--s-4) var(--s-5); border-bottom: 1px solid var(--border); }
	.row-link { font-weight: 500; }
	.row-link:hover { color: var(--accent-ink); text-decoration: underline; }
	@media (max-width: 768px) {
		.p-hero, .p-split { grid-template-columns: 1fr; }
	}
</style>
