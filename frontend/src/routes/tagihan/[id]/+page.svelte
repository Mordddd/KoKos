<script lang="ts">
	import { page } from '$app/stores';
	import { api, ApiError } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, periodId, methodLabel, dateTimeId, todayIso, formatBytes } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type InvoiceDetail = {
		invoice: {
			id: number;
			number: string;
			tenant_id: number;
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
			cancel_reason: string | null;
		};
		items: {
			id: number;
			kind: string;
			description: string;
			quantity: number;
			unit_price: number;
			amount: number;
			meter_previous: number | null;
			meter_current: number | null;
		}[];
		payments: {
			id: number;
			receipt_number: string;
			amount: number;
			paid_at: string;
			method: string;
			reference: string | null;
			voided_at: string | null;
			void_reason: string | null;
			recorded_by_name: string | null;
		}[];
		proofs: {
			id: number;
			payment_id: number | null;
			original_name: string;
			mime: string;
			size_bytes: number;
			claimed_amount: number | null;
			status: string;
			review_note: string | null;
			created_at: string;
		}[];
		tenant: { phone: string | null; email: string | null } | null;
		organization: { name: string; phone: string | null; address: string | null; payment_info: string | null };
		reminders: { id: number; kind: string; channel: string; created_at: string; by: string | null }[];
		activity: { action: string; detail: string; by: string | null; created_at: string }[];
	};

	const invId = $derived(Number($page.params.id));
	let data = $state<InvoiceDetail | null>(null);
	let loading = $state(true);

	// Modals
	let payOpen = $state(false);
	let editOpen = $state(false);
	let cancelOpen = $state(false);
	let waOpen = $state(false);
	let busy = $state(false);

	let payForm = $state({ amount: 0, paid_at: todayIso(), method: 'transfer', reference: '', notes: '', proof_id: undefined as number | undefined });
	let draftForm = $state({ due_date: '', discount: 0, notes: '', extras: [] as { description: string; amount: number }[] });
	let waMsg = $state('');
	let uploadFile = $state<File | null>(null);
	let uploadAmount = $state('');

	async function load() {
		loading = true;
		try {
			data = await api<InvoiceDetail>(`/invoices/${invId}`);
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Tagihan tidak ditemukan');
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		if (invId) load();
	});

	const remaining = $derived(data ? Math.max(0, data.invoice.total - data.invoice.paid) : 0);

	function openPay(proofId?: number, claimed?: number | null) {
		payForm = {
			amount: claimed && claimed > 0 && claimed <= remaining ? claimed : remaining,
			paid_at: todayIso(),
			method: 'transfer',
			reference: '',
			notes: '',
			proof_id: proofId
		};
		payOpen = true;
	}

	function openEditDraft() {
		if (!data) return;
		draftForm = {
			due_date: data.invoice.due_date,
			discount: data.invoice.discount,
			notes: data.invoice.notes ?? '',
			extras: data.items
				.filter((i) => i.kind === 'other')
				.map((i) => ({ description: i.description, amount: i.amount }))
		};
		editOpen = true;
	}

	function openWa() {
		if (!data) return;
		const inv = data.invoice;
		waMsg = `Halo ${inv.tenant_name}, ini pengingat pembayaran kos untuk periode ${periodId(inv.period)} sebesar ${rupiah(remaining)}. Jatuh tempo pembayaran pada ${dateId(inv.due_date)}. Terima kasih.`;
		waOpen = true;
	}

	async function submitPayment(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			const res = await api<{ receipt_number: string }>(`/invoices/${invId}/payments`, {
				method: 'POST',
				body: {
					amount: Number(payForm.amount),
					paid_at: payForm.paid_at,
					method: payForm.method,
					reference: payForm.reference,
					notes: payForm.notes,
					proof_id: payForm.proof_id
				}
			});
			toast.ok(`Pembayaran dicatat (${res.receipt_number})`);
			payOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal mencatat pembayaran');
		} finally {
			busy = false;
		}
	}

	async function saveDraft(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api(`/invoices/${invId}`, {
				method: 'PUT',
				body: {
					due_date: draftForm.due_date,
					discount: Number(draftForm.discount || 0),
					notes: draftForm.notes,
					extras: draftForm.extras.map((x) => ({ description: x.description, amount: Number(x.amount || 0) }))
				}
			});
			toast.ok('Draf tagihan diperbarui');
			editOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal menyimpan draf');
		} finally {
			busy = false;
		}
	}

	async function issueNow() {
		busy = true;
		try {
			await api(`/invoices/${invId}/issue`, { method: 'POST' });
			toast.ok('Tagihan berhasil diterbitkan');
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menerbitkan');
		} finally {
			busy = false;
		}
	}

	async function doCancel(reason: string) {
		busy = true;
		try {
			await api(`/invoices/${invId}/cancel`, { method: 'POST', body: { reason } });
			toast.ok('Tagihan dibatalkan');
			cancelOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal membatalkan');
		} finally {
			busy = false;
		}
	}

	async function uploadProof(e: SubmitEvent) {
		e.preventDefault();
		if (!uploadFile) return;
		busy = true;
		try {
			const fd = new FormData();
			fd.append('file', uploadFile);
			if (uploadAmount) fd.append('claimed_amount', uploadAmount);
			await api(`/invoices/${invId}/proofs`, { method: 'POST', formData: fd });
			toast.ok('Bukti pembayaran diunggah');
			uploadFile = null;
			uploadAmount = '';
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal mengunggah bukti');
		} finally {
			busy = false;
		}
	}

	async function logWaAndOpen(channel: 'whatsapp' | 'copy') {
		if (!data) return;
		const kind = data.invoice.state === 'overdue' ? 'overdue' : 'upcoming';
		if (channel === 'copy') {
			await navigator.clipboard.writeText(waMsg);
			toast.ok('Pesan pengingat disalin');
		} else {
			const raw = (data.tenant?.phone ?? '').replace(/\D/g, '');
			const phone = raw.startsWith('0') ? '62' + raw.slice(1) : raw;
			if (!phone) {
				toast.error('Nomor WhatsApp penyewa belum diisi');
				return;
			}
			window.open(`https://wa.me/${phone}?text=${encodeURIComponent(waMsg)}`, '_blank', 'noopener');
			toast.ok('Tautan WhatsApp dibuka dan dicatat');
		}
		try {
			await api('/reminders', { method: 'POST', body: { invoice_id: invId, kind, channel, message: waMsg } });
			waOpen = false;
			await load();
		} catch {
			// quiet
		}
	}
</script>

<svelte:head>
	<title>{data?.invoice.number ?? 'Detail tagihan'} — Kosan</title>
</svelte:head>

<div class="enter">
	<a href="/tagihan" class="back-link no-print">
		<Icon name="back" size={16} />
		<span>Semua tagihan</span>
	</a>

	{#if loading}
		<Skeleton height="360px" radius="14px" />
	{:else if data}
		{@const inv = data.invoice}
		<div class="page-head no-print" style="margin-top: var(--s-2)">
			<div style="display:flex;align-items:center;gap:12px;flex-wrap:wrap">
				<h1 class="mono" style="font-size:24px">{inv.number}</h1>
				<StatusBadge status={inv.state} />
			</div>
			<div class="page-actions">
				<button type="button" class="btn btn-secondary" onclick={() => window.print()}>
					<Icon name="printer" size={16} />
					<span>Cetak</span>
				</button>
				{#if inv.status === 'draft'}
					<button type="button" class="btn btn-secondary" onclick={openEditDraft}>Ubah draf</button>
					<button type="button" class="btn btn-primary" onclick={issueNow} disabled={busy}>Terbitkan</button>
				{/if}
				{#if inv.status === 'issued' && remaining > 0}
					<button type="button" class="btn btn-secondary" onclick={openWa}>
						<Icon name="chat" size={16} />
						<span>Pengingat WA</span>
					</button>
					<button type="button" class="btn btn-primary" onclick={() => openPay()}>
						<Icon name="wallet" size={16} />
						<span>Catat pembayaran</span>
					</button>
				{/if}
				{#if (inv.status === 'draft' || (inv.status === 'issued' && auth.isOwner)) && inv.paid === 0}
					<button type="button" class="btn btn-danger" onclick={() => (cancelOpen = true)}>Batalkan</button>
				{/if}
			</div>
		</div>

		<div class="inv-layout">
			<!-- Printable Invoice Sheet -->
			<article class="card inv-sheet">
				<div class="sheet-head">
					<div>
						<div class="sheet-org">{data.organization.name}</div>
						{#if data.organization.address}
							<div class="muted" style="font-size:12px">{data.organization.address}</div>
						{/if}
						{#if data.organization.phone}
							<div class="muted mono" style="font-size:12px">{data.organization.phone}</div>
						{/if}
					</div>
					<div class="text-right">
						<div class="muted" style="font-size:12px">Nomor tagihan</div>
						<div class="mono" style="font-size:16px;font-weight:500">{inv.number}</div>
						<div class="muted" style="font-size:12px;margin-top:4px">Periode {periodId(inv.period)}</div>
					</div>
				</div>

				<div class="sheet-meta">
					<div>
						<div class="meta-k">Ditagihkan kepada</div>
						<div style="font-weight:500">{inv.tenant_name}</div>
						<div class="secondary" style="font-size:13px">{inv.property_name} · Kamar <span class="mono">{inv.room_number}</span></div>
					</div>
					<div>
						<div class="meta-k">Tanggal terbit</div>
						<div>{dateId(inv.issue_date)}</div>
					</div>
					<div>
						<div class="meta-k">Jatuh tempo</div>
						<div style="font-weight:500">{dateId(inv.due_date)}</div>
					</div>
				</div>

				<table class="data sheet-table">
					<thead>
						<tr>
							<th>Rincian biaya</th>
							<th class="text-right">Jumlah</th>
							<th class="text-right">Harga satuan</th>
							<th class="text-right">Subtotal</th>
						</tr>
					</thead>
					<tbody>
						{#each data.items as it}
							<tr>
								<td>
									<div>{it.description}</div>
									{#if it.meter_previous !== null && it.meter_current !== null}
										<div class="muted mono" style="font-size:12px">
											Meteran {it.meter_previous} → {it.meter_current}
										</div>
									{/if}
								</td>
								<td class="text-right mono">{it.quantity}</td>
								<td class="text-right mono">{rupiah(it.unit_price)}</td>
								<td class="text-right mono">{rupiah(it.amount)}</td>
							</tr>
						{/each}
					</tbody>
				</table>

				<div class="sheet-totals">
					<div class="tot-row"><span class="secondary">Subtotal</span><span class="mono">{rupiah(inv.subtotal)}</span></div>
					{#if inv.previous_balance > 0}
						<div class="tot-row"><span class="secondary">Sisa sebelumnya</span><span class="mono">{rupiah(inv.previous_balance)}</span></div>
					{/if}
					{#if inv.discount > 0}
						<div class="tot-row"><span class="secondary">Diskon</span><span class="mono">-{rupiah(inv.discount)}</span></div>
					{/if}
					<div class="tot-row tot-grand"><span>Total tagihan</span><span class="mono">{rupiah(inv.total)}</span></div>
					<div class="tot-row"><span class="secondary">Sudah dibayar</span><span class="mono tone-ok">{rupiah(inv.paid)}</span></div>
					<div class="tot-row tot-rem"><span>Sisa harus dibayar</span><span class="mono">{rupiah(remaining)}</span></div>
				</div>

				{#if inv.notes}
					<div class="sheet-note"><strong>Catatan:</strong> {inv.notes}</div>
				{/if}
				{#if inv.cancel_reason}
					<div class="callout callout-error" style="margin-top:var(--s-4)">Alasan batal: {inv.cancel_reason}</div>
				{/if}
				{#if data.organization.payment_info}
					<div class="pay-info">
						<div class="meta-k">Informasi pembayaran</div>
						<pre>{data.organization.payment_info}</pre>
					</div>
				{/if}
			</article>

			<!-- Right sidebar panels -->
			<div class="side-col no-print">
				<section class="card">
					<div class="sec-head">
						<h3>Riwayat pembayaran</h3>
						<span class="mono muted" style="font-size:12px">{data.payments.length}</span>
					</div>
					{#if data.payments.length === 0}
						<p class="muted" style="font-size:13px">Belum ada pembayaran untuk tagihan ini.</p>
					{:else}
						<div class="pay-list">
							{#each data.payments as p}
								<a href="/pembayaran/{p.id}" class="pay-item" style={p.voided_at ? 'opacity:0.55;text-decoration:line-through' : ''}>
									<div>
										<div class="mono" style="font-size:13px;font-weight:500">{p.receipt_number}</div>
										<div class="muted" style="font-size:12px">{methodLabel(p.method)} · {dateId(p.paid_at)}</div>
									</div>
									<span class="mono" style="font-weight:500">{rupiah(p.amount)}</span>
								</a>
							{/each}
						</div>
					{/if}
				</section>

				<section class="card">
					<div class="sec-head">
						<h3>Bukti pembayaran</h3>
						<span class="mono muted" style="font-size:12px">{data.proofs.length}</span>
					</div>
					{#each data.proofs as pr}
						<div class="proof-card">
							<div style="display:flex;justify-content:space-between;align-items:center;gap:8px">
								<a href="/api/proofs/{pr.id}/file" target="_blank" rel="noopener" class="row-link truncate" style="font-size:13px">
									{pr.original_name}
								</a>
								<StatusBadge status={pr.status} />
							</div>
							<div class="muted" style="font-size:12px">
								{formatBytes(pr.size_bytes)}{pr.claimed_amount ? ` · Klaim ${rupiah(pr.claimed_amount)}` : ''}
							</div>
							{#if pr.status === 'pending' && inv.status === 'issued' && remaining > 0}
								<button type="button" class="btn btn-primary btn-sm" onclick={() => openPay(pr.id, pr.claimed_amount)}>
									Terima & catat bayar
								</button>
							{/if}
						</div>
					{/each}
					{#if inv.status === 'issued'}
						<form onsubmit={uploadProof} class="upload-mini">
							<label class="file-picker">
								<Icon name="upload" size={15} />
								<span class="truncate">{uploadFile ? uploadFile.name : 'Pilih berkas bukti (JPG/PNG/PDF)'}</span>
								<input type="file" class="sr-only" accept="image/*,application/pdf" onchange={(e) => (uploadFile = (e.currentTarget as HTMLInputElement).files?.[0] ?? null)} />
							</label>
							<input type="number" min="0" class="input mono" style="height:34px" bind:value={uploadAmount} placeholder="Nominal (opsional)" />
							<button type="submit" class="btn btn-secondary btn-sm" disabled={!uploadFile || busy}>Unggah bukti</button>
						</form>
					{/if}
				</section>

				{#if data.activity.length > 0}
					<section class="card">
						<h3 style="margin-bottom:var(--s-3)">Jejak aktivitas</h3>
						<div class="act-mini">
							{#each data.activity as a}
								<div class="am-row">
									<div>{a.detail}</div>
									<div class="muted" style="font-size:11px">{a.by ?? 'Sistem'} · {dateTimeId(a.created_at)}</div>
								</div>
							{/each}
						</div>
					</section>
				{/if}
			</div>
		</div>
	{/if}
</div>

<Modal open={payOpen} title="Catat pembayaran" subtitle={data ? `Sisa tagihan ${rupiah(remaining)}` : ''} width="sm" onclose={() => (payOpen = false)}>
	<form id="pay-form" onsubmit={submitPayment} style="display:flex;flex-direction:column;gap:14px">
		<div class="field">
			<label for="pf-amt">Nominal (Rp)</label>
			<input id="pf-amt" type="number" min="1" max={remaining} class="input mono" bind:value={payForm.amount} required />
		</div>
		<div class="field">
			<label for="pf-date">Tanggal bayar</label>
			<input id="pf-date" type="date" class="input" bind:value={payForm.paid_at} required />
		</div>
		<div class="field">
			<label for="pf-met">Metode</label>
			<select id="pf-met" class="select" bind:value={payForm.method}>
				<option value="transfer">Transfer bank</option>
				<option value="qris">QRIS</option>
				<option value="cash">Tunai</option>
				<option value="other">Lainnya</option>
			</select>
		</div>
		<div class="field">
			<label for="pf-ref">Nomor referensi (opsional)</label>
			<input id="pf-ref" class="input mono" bind:value={payForm.reference} placeholder="TRF-..." />
		</div>
		<div class="field">
			<label for="pf-note">Catatan</label>
			<input id="pf-note" class="input" bind:value={payForm.notes} />
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (payOpen = false)}>Batal</button>
		<button type="submit" form="pay-form" class="btn btn-primary" disabled={busy}>
			{busy ? 'Menyimpan...' : 'Simpan pembayaran'}
		</button>
	{/snippet}
</Modal>

<Modal open={editOpen} title="Ubah draf tagihan" width="md" onclose={() => (editOpen = false)}>
	<form id="draft-form" onsubmit={saveDraft} style="display:flex;flex-direction:column;gap:16px">
		<div class="form-grid">
			<div class="field">
				<label for="df-due">Jatuh tempo</label>
				<input id="df-due" type="date" class="input" bind:value={draftForm.due_date} required />
			</div>
			<div class="field">
				<label for="df-disc">Diskon (Rp)</label>
				<input id="df-disc" type="number" min="0" class="input mono" bind:value={draftForm.discount} />
			</div>
		</div>
		<div>
			<div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
				<span class="field-label">Biaya tambahan</span>
				<button type="button" class="btn btn-secondary btn-sm" onclick={() => (draftForm.extras = [...draftForm.extras, { description: '', amount: 0 }])}>
					Tambah baris
				</button>
			</div>
			{#each draftForm.extras as ex, i}
				<div style="display:grid;grid-template-columns:1fr 130px 32px;gap:8px;margin-bottom:8px">
					<input class="input" bind:value={ex.description} placeholder="Misal: Laundry, parkir" required />
					<input type="number" min="1" class="input mono" bind:value={ex.amount} required />
					<button type="button" class="btn btn-ghost btn-icon btn-sm" onclick={() => (draftForm.extras = draftForm.extras.filter((_, idx) => idx !== i))} aria-label="Hapus baris">
						<Icon name="close" size={14} />
					</button>
				</div>
			{/each}
		</div>
		<div class="field">
			<label for="df-notes">Catatan</label>
			<textarea id="df-notes" class="textarea" rows="2" bind:value={draftForm.notes}></textarea>
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (editOpen = false)}>Batal</button>
		<button type="submit" form="draft-form" class="btn btn-primary" disabled={busy}>Simpan draf</button>
	{/snippet}
</Modal>

<Modal open={waOpen} title="Siapkan pengingat WhatsApp" subtitle="Pesan dibuka di WhatsApp dan belum terkirim otomatis sampai Anda menekan kirim" width="md" onclose={() => (waOpen = false)}>
	<div class="field">
		<label for="wa-msg">Isi pesan</label>
		<textarea id="wa-msg" class="textarea" rows="4" bind:value={waMsg}></textarea>
	</div>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => logWaAndOpen('copy')}>
			<Icon name="copy" size={16} />
			<span>Salin pesan</span>
		</button>
		<button type="button" class="btn btn-primary" onclick={() => logWaAndOpen('whatsapp')}>
			<Icon name="external" size={16} />
			<span>Buka WhatsApp</span>
		</button>
	{/snippet}
</Modal>

<ConfirmDialog
	open={cancelOpen}
	title="Batalkan tagihan"
	message="Tagihan yang dibatalkan tidak lagi dihitung sebagai piutang. Sisa tagihan lama yang dialihkan akan kembali aktif."
	confirmLabel="Batalkan tagihan"
	danger
	requireReason
	reasonLabel="Alasan pembatalan"
	{busy}
	onconfirm={doCancel}
	onclose={() => (cancelOpen = false)}
/>

<style>
	.back-link { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; color: var(--text-secondary); margin-bottom: var(--s-2); }
	.inv-layout { display: grid; grid-template-columns: 1.65fr 1fr; gap: var(--s-4); align-items: start; }
	.inv-sheet { padding: var(--s-6); }
	.sheet-head { display: flex; justify-content: space-between; gap: var(--s-4); padding-bottom: var(--s-5); border-bottom: 1px solid var(--border); }
	.sheet-org { font-size: 19px; font-weight: 600; margin-bottom: 4px; }
	.sheet-meta { display: grid; grid-template-columns: 1.4fr 1fr 1fr; gap: var(--s-4); padding: var(--s-5) 0; font-size: 14px; }
	.meta-k { font-size: 12px; color: var(--text-muted); margin-bottom: 4px; }
	.sheet-table { margin-top: var(--s-2); border: 1px solid var(--border); }
	.sheet-totals { margin-left: auto; max-width: 300px; margin-top: var(--s-5); display: flex; flex-direction: column; gap: 8px; font-size: 14px; }
	.tot-row { display: flex; justify-content: space-between; }
	.tot-grand { padding-top: 8px; border-top: 1px solid var(--border); font-weight: 500; font-size: 15px; }
	.tot-rem { padding-top: 8px; border-top: 1px solid var(--border-strong); font-weight: 600; font-size: 16px; }
	.tone-ok { color: var(--paid); }
	.sheet-note { margin-top: var(--s-5); font-size: 13px; color: var(--text-secondary); }
	.pay-info { margin-top: var(--s-5); padding: var(--s-4); background: var(--bg); border-radius: var(--r-md); border: 1px solid var(--border); }
	.pay-info pre { margin: 0; font-family: var(--font-mono); font-size: 12px; white-space: pre-wrap; color: var(--text-secondary); }

	.side-col { display: flex; flex-direction: column; gap: var(--s-4); }
	.sec-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: var(--s-3); }
	.pay-list { display: flex; flex-direction: column; gap: var(--s-2); }
	.pay-item { display: flex; justify-content: space-between; align-items: center; padding: 10px; border: 1px solid var(--border); border-radius: var(--r-md); }
	.pay-item:hover { background: var(--surface-hover); }
	.proof-card { display: flex; flex-direction: column; gap: 8px; padding: var(--s-3); border: 1px solid var(--border); border-radius: var(--r-md); margin-bottom: var(--s-2); }
	.row-link { font-weight: 500; color: var(--accent-ink); }
	.upload-mini { display: flex; flex-direction: column; gap: 8px; margin-top: var(--s-3); padding-top: var(--s-3); border-top: 1px solid var(--border); font-size: 12px; }
	.file-picker { display: flex; align-items: center; gap: 8px; height: 34px; padding: 0 12px; border: 1px dashed var(--border-strong); border-radius: var(--r-md); background: var(--bg); color: var(--text-secondary); font-size: 13px; cursor: pointer; transition: border-color var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease); }
	.file-picker:hover { border-color: var(--accent); color: var(--text); }
	.sr-only { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip: rect(0, 0, 0, 0); border: 0; }
	.act-mini { display: flex; flex-direction: column; gap: 10px; font-size: 12px; }
	.am-row { padding-bottom: 8px; border-bottom: 1px solid var(--border); }
	.am-row:last-child { border-bottom: 0; padding-bottom: 0; }
	@media (max-width: 1020px) {
		.inv-layout { grid-template-columns: 1fr; }
		.sheet-meta { grid-template-columns: 1fr; }
	}
</style>
