<script lang="ts">
	import { page } from '$app/stores';
	import { api } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, periodId, methodLabel } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type PayDetail = {
		payment: {
			id: number;
			receipt_number: string;
			invoice_id: number;
			invoice_number: string;
			period: string;
			tenant_name: string;
			property_name: string;
			room_number: string;
			amount: number;
			paid_at: string;
			method: string;
			reference: string | null;
			notes: string | null;
			voided_at: string | null;
			void_reason: string | null;
			recorded_by_name: string | null;
		};
		invoice: { total: number; paid: number; state: string };
		organization: { name: string; phone: string | null; address: string | null };
	};

	const pid = $derived(Number($page.params.id));
	let data = $state<PayDetail | null>(null);
	let loading = $state(true);
	let voidOpen = $state(false);
	let busy = $state(false);

	async function load() {
		loading = true;
		try {
			data = await api<PayDetail>(`/payments/${pid}`);
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Kuitansi tidak ditemukan');
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		if (pid) load();
	});

	async function doVoid(reason: string) {
		busy = true;
		try {
			await api(`/payments/${pid}/void`, { method: 'POST', body: { reason } });
			toast.ok('Pembayaran dibatalkan');
			voidOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal membatalkan');
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>{data?.payment.receipt_number ?? 'Kuitansi'} — Kosan</title>
</svelte:head>

<div class="enter" style="max-width:720px">
	<a href="/pembayaran" class="back-link no-print">
		<Icon name="back" size={16} />
		<span>Semua pembayaran</span>
	</a>

	{#if loading}
		<Skeleton height="320px" radius="14px" />
	{:else if data}
		{@const p = data.payment}
		<div class="page-head no-print" style="margin-top: var(--s-2)">
			<h1 class="mono" style="font-size:24px">{p.receipt_number}</h1>
			<div class="page-actions">
				<button type="button" class="btn btn-secondary" onclick={() => window.print()}>
					<Icon name="printer" size={16} />
					<span>Cetak kuitansi</span>
				</button>
				{#if auth.isOwner && !p.voided_at}
					<button type="button" class="btn btn-danger" onclick={() => (voidOpen = true)}>Batalkan</button>
				{/if}
			</div>
		</div>

		<article class="card receipt">
			<div class="rc-head">
				<div>
					<div style="font-size:19px;font-weight:600">{data.organization.name}</div>
					<div class="muted" style="font-size:12px">{data.organization.address ?? ''}</div>
					<div class="muted mono" style="font-size:12px">{data.organization.phone ?? ''}</div>
				</div>
				<div class="text-right">
					<div class="muted" style="font-size:12px">Kuitansi pembayaran</div>
					<div class="mono" style="font-size:16px;font-weight:500">{p.receipt_number}</div>
				</div>
			</div>

			{#if p.voided_at}
				<div class="callout callout-error" style="margin: var(--s-4) 0">
					Pembayaran ini telah dibatalkan. Alasan: {p.void_reason}
				</div>
			{/if}

			<div class="rc-amount">
				<span class="muted" style="font-size:13px">Nominal diterima</span>
				<strong class="mono">{rupiah(p.amount)}</strong>
			</div>

			<dl class="rc-kv">
				<dt>Diterima dari</dt><dd style="font-weight:500">{p.tenant_name}</dd>
				<dt>Properti / Kamar</dt><dd>{p.property_name} · Kamar <span class="mono">{p.room_number}</span></dd>
				<dt>Untuk tagihan</dt><dd><a href="/tagihan/{p.invoice_id}" class="mono">{p.invoice_number}</a> ({periodId(p.period)})</dd>
				<dt>Tanggal bayar</dt><dd>{dateId(p.paid_at)}</dd>
				<dt>Metode</dt><dd>{methodLabel(p.method)}</dd>
				{#if p.reference}<dt>Referensi</dt><dd class="mono">{p.reference}</dd>{/if}
				{#if p.notes}<dt>Catatan</dt><dd>{p.notes}</dd>{/if}
				<dt>Dicatat oleh</dt><dd>{p.recorded_by_name ?? 'Sistem'}</dd>
			</dl>

			<div class="rc-foot muted">
				<span>Status tagihan saat ini: {data.invoice.state === 'paid' ? 'Lunas' : 'Sisa ' + rupiah(Math.max(0, data.invoice.total - data.invoice.paid))}</span>
				<span>Dokumen sah tanpa tanda tangan basah</span>
			</div>
		</article>
	{/if}
</div>

<ConfirmDialog
	open={voidOpen}
	title="Batalkan pembayaran"
	message="Catatan tidak dihapus demi audit, tetapi tidak lagi dihitung sebagai uang masuk pada tagihan terkait."
	confirmLabel="Batalkan pembayaran"
	danger
	requireReason
	reasonLabel="Alasan pembatalan"
	{busy}
	onconfirm={doVoid}
	onclose={() => (voidOpen = false)}
/>

<style>
	.back-link { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; color: var(--text-secondary); margin-bottom: var(--s-2); }
	.receipt { padding: var(--s-8); }
	.rc-head { display: flex; justify-content: space-between; gap: var(--s-4); padding-bottom: var(--s-5); border-bottom: 1px solid var(--border); }
	.rc-amount { margin: var(--s-6) 0; padding: var(--s-5); background: var(--accent-soft); border-radius: var(--r-md); display: flex; flex-direction: column; gap: 4px; }
	.rc-amount strong { font-size: 30px; font-weight: 500; color: var(--accent-ink); }
	.rc-kv { display: grid; grid-template-columns: 150px 1fr; gap: 12px var(--s-4); font-size: 14px; margin: 0; }
	.rc-kv dt { color: var(--text-muted); }
	.rc-kv dd { margin: 0; }
	.rc-foot { margin-top: var(--s-6); padding-top: var(--s-4); border-top: 1px solid var(--border); display: flex; justify-content: space-between; gap: var(--s-3); flex-wrap: wrap; font-size: 12px; }
</style>
