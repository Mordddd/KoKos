<script lang="ts">
	import { page } from '$app/stores';
	import { api } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, periodId, methodLabel, formatBytes } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type InvDetail = {
		invoice: {
			id: number;
			number: string;
			tenant_name: string;
			property_name: string;
			room_number: string;
			period: string;
			issue_date: string;
			due_date: string;
			subtotal: number;
			discount: number;
			previous_balance: number;
			total: number;
			paid: number;
			status: string;
			state: string;
			notes: string | null;
		};
		items: { description: string; quantity: number; unit_price: number; amount: number; meter_previous: number | null; meter_current: number | null }[];
		payments: { id: number; receipt_number: string; amount: number; paid_at: string; method: string; voided_at: string | null }[];
		proofs: { id: number; original_name: string; size_bytes: number; claimed_amount: number | null; status: string; review_note: string | null }[];
		organization: { name: string; phone: string | null; address: string | null; payment_info: string | null };
	};

	const invId = $derived(Number($page.params.id));
	let data = $state<InvDetail | null>(null);
	let loading = $state(true);
	let file = $state<File | null>(null);
	let claimed = $state('');
	let busy = $state(false);

	async function load() {
		loading = true;
		try {
			data = await api<InvDetail>(`/invoices/${invId}`);
			const rem = Math.max(0, data.invoice.total - data.invoice.paid);
			if (!claimed && rem > 0) claimed = String(rem);
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Tagihan tidak ditemukan');
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		if (invId) load();
	});

	async function upload(e: SubmitEvent) {
		e.preventDefault();
		if (!file) return;
		busy = true;
		try {
			const fd = new FormData();
			fd.append('file', file);
			if (claimed) fd.append('claimed_amount', claimed);
			await api(`/invoices/${invId}/proofs`, { method: 'POST', formData: fd });
			toast.ok('Bukti pembayaran berhasil dikirim ke pengelola');
			file = null;
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal mengunggah bukti');
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>{data?.invoice.number ?? 'Tagihan'} — Portal Kosan</title>
</svelte:head>

<div class="enter">
	<a href="/portal" class="back-link no-print">
		<Icon name="back" size={16} />
		<span>Kembali ke portal</span>
	</a>

	{#if loading}
		<Skeleton height="320px" radius="14px" />
	{:else if data}
		{@const inv = data.invoice}
		{@const rem = Math.max(0, inv.total - inv.paid)}
		<div class="page-head no-print" style="margin-top:var(--s-2)">
			<div style="display:flex;align-items:center;gap:12px;flex-wrap:wrap">
				<h1 class="mono" style="font-size:22px">{inv.number}</h1>
				<StatusBadge status={inv.state} />
			</div>
			<div class="page-actions">
				<button type="button" class="btn btn-secondary" onclick={() => window.print()}>
					<Icon name="printer" size={16} />
					<span>Cetak / PDF</span>
				</button>
				{#if rem > 0 && inv.status === 'issued'}
					<a href="/portal/bayar/{inv.id}" class="btn btn-primary">
						<Icon name="wallet" size={16} />
						<span>Bayar Sekarang</span>
					</a>
				{/if}
			</div>
		</div>

		<article class="card" style="padding:var(--s-6)">
			<div style="display:flex;justify-content:space-between;gap:16px;padding-bottom:var(--s-4);border-bottom:1px solid var(--border)">
				<div>
					<div style="font-size:18px;font-weight:600">{data.organization.name}</div>
					<div class="muted" style="font-size:13px">{inv.property_name} · Kamar <span class="mono">{inv.room_number}</span></div>
				</div>
				<div class="text-right">
					<div class="muted" style="font-size:12px">Periode</div>
					<div style="font-weight:500">{periodId(inv.period)}</div>
					<div class="muted" style="font-size:12px">Jatuh tempo {dateId(inv.due_date)}</div>
				</div>
			</div>

			<table class="data" style="margin-top:var(--s-4);border:1px solid var(--border)">
				<thead>
					<tr><th>Rincian</th><th class="text-right">Jumlah</th><th class="text-right">Harga</th><th class="text-right">Subtotal</th></tr>
				</thead>
				<tbody>
					{#each data.items as it}
						<tr>
							<td>
								{it.description}
								{#if it.meter_previous !== null && it.meter_current !== null}
									<div class="muted mono" style="font-size:12px">Meteran {it.meter_previous} → {it.meter_current}</div>
								{/if}
							</td>
							<td class="text-right mono">{it.quantity}</td>
							<td class="text-right mono">{rupiah(it.unit_price)}</td>
							<td class="text-right mono">{rupiah(it.amount)}</td>
						</tr>
					{/each}
				</tbody>
			</table>

			<div class="tot-box">
				<div class="tr"><span class="secondary">Total</span><span class="mono">{rupiah(inv.total)}</span></div>
				<div class="tr"><span class="secondary">Sudah dibayar</span><span class="mono" style="color:var(--paid)">{rupiah(inv.paid)}</span></div>
				<div class="tr grand"><span>Sisa tagihan</span><span class="mono">{rupiah(rem)}</span></div>
			</div>
		</article>

		<div class="sub-grid no-print">
			{#if rem > 0}
				<section class="card">
					<h2 style="margin-bottom:4px">Unggah bukti pembayaran</h2>
					<p class="muted" style="font-size:13px;margin-bottom:var(--s-4)">Format JPG, PNG, WebP, atau PDF (maksimal 5 MB)</p>
					<form onsubmit={upload} style="display:flex;flex-direction:column;gap:12px">
						<div class="field">
							<span class="field-label">Berkas bukti transfer</span>
							<label class="file-picker">
								<Icon name="upload" size={16} />
								<span class="truncate">{file ? file.name : 'Pilih berkas gambar atau PDF'}</span>
								<input id="up-file" type="file" class="sr-only" accept="image/*,application/pdf" required onchange={(e) => (file = (e.currentTarget as HTMLInputElement).files?.[0] ?? null)} />
							</label>
						</div>
						<div class="field">
							<label for="up-amt">Nominal transfer (Rp)</label>
							<input id="up-amt" type="number" min="1" class="input mono" bind:value={claimed} />
						</div>
						<button type="submit" class="btn btn-primary" disabled={!file || busy}>
							<Icon name="upload" size={16} />
							<span>{busy ? 'Mengirim...' : 'Kirim bukti pembayaran'}</span>
						</button>
					</form>
				</section>
			{/if}

			<section class="card">
				<h2 style="margin-bottom:var(--s-3)">Status bukti & kuitansi</h2>
				{#each data.proofs as pr}
					<div class="item-line">
						<div>
							<a href="/api/proofs/{pr.id}/file" target="_blank" rel="noopener" class="row-link">{pr.original_name}</a>
							<div class="muted" style="font-size:12px">{formatBytes(pr.size_bytes)}{pr.review_note ? ` · ${pr.review_note}` : ''}</div>
						</div>
						<StatusBadge status={pr.status} />
					</div>
				{/each}
				{#each data.payments.filter((p) => !p.voided_at) as p}
					<div class="item-line">
						<div>
							<div class="mono" style="font-weight:500">{p.receipt_number}</div>
							<div class="muted" style="font-size:12px">{methodLabel(p.method)} · {dateId(p.paid_at)}</div>
						</div>
						<span class="mono" style="font-weight:500">{rupiah(p.amount)}</span>
					</div>
				{/each}
				{#if data.proofs.length === 0 && data.payments.length === 0}
					<p class="muted" style="font-size:13px">Belum ada bukti atau kuitansi untuk tagihan ini.</p>
				{/if}
			</section>
		</div>
	{/if}
</div>

<style>
	.back-link { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; color: var(--text-secondary); margin-bottom: var(--s-2); }
	.tot-box { margin-left: auto; max-width: 280px; margin-top: var(--s-5); display: flex; flex-direction: column; gap: 8px; font-size: 14px; }
	.tr { display: flex; justify-content: space-between; }
	.grand { padding-top: 8px; border-top: 1px solid var(--border-strong); font-weight: 600; font-size: 16px; }
	.sub-grid { display: grid; grid-template-columns: 1fr 1fr; gap: var(--s-4); margin-top: var(--s-5); align-items: start; }
	.item-line { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 10px 0; border-bottom: 1px solid var(--border); font-size: 13px; }
	.item-line:last-child { border-bottom: 0; }
	.row-link { font-weight: 500; color: var(--accent-ink); }
	.file-picker { display: flex; align-items: center; gap: 8px; height: 38px; padding: 0 12px; border: 1px dashed var(--border-strong); border-radius: var(--r-md); background: var(--bg); color: var(--text-secondary); font-size: 13px; cursor: pointer; transition: border-color var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease); }
	.file-picker:hover { border-color: var(--accent); color: var(--text); }
	.sr-only { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip: rect(0, 0, 0, 0); border: 0; }
	@media (max-width: 768px) {
		.sub-grid { grid-template-columns: 1fr; }
	}
</style>
