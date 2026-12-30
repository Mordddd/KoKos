<script lang="ts">
	import { onMount } from 'svelte';
	import { page as pageStore } from '$app/stores';
	import { api, qs, ApiError } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, methodLabel, periodId, formatBytes, todayIso } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import Pagination from '$lib/components/Pagination.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type PaymentRow = {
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
		voided_at: string | null;
	};

	type ProofRow = {
		id: number;
		invoice_id: number;
		invoice_number: string;
		period: string;
		tenant_name: string;
		property_name: string;
		room_number: string;
		invoice_total: number;
		invoice_paid: number;
		original_name: string;
		mime: string;
		size_bytes: number;
		claimed_amount: number | null;
		status: string;
		review_note: string | null;
		created_at: string;
	};

	let tab = $state<'payments' | 'proofs'>('payments');
	let items = $state<PaymentRow[]>([]);
	let proofs = $state<ProofRow[]>([]);
	let total = $state(0);
	let page = $state(1);
	let perPage = 15;
	let loading = $state(true);

	let q = $state('');
	let method = $state('');
	let status = $state('');
	let from = $state('');
	let to = $state('');

	let acceptProof = $state<ProofRow | null>(null);
	let acceptForm = $state({ amount: 0, paid_at: todayIso(), method: 'transfer', reference: '', notes: '' });
	let rejectTarget = $state<ProofRow | null>(null);
	let busy = $state(false);

	async function loadPayments() {
		loading = true;
		try {
			const res = await api<{ items: PaymentRow[]; total: number }>(
				'/payments' + qs({ q, method, status, from, to, page, per_page: perPage })
			);
			items = res.items;
			total = res.total;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat pembayaran');
		} finally {
			loading = false;
		}
	}

	async function loadProofs() {
		loading = true;
		try {
			proofs = await api<ProofRow[]>('/proofs');
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat bukti pembayaran');
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		if ($pageStore.url.searchParams.get('tab') === 'proofs') tab = 'proofs';
		loadPayments();
		loadProofs();
	});

	const pendingCount = $derived(proofs.filter((p) => p.status === 'pending').length);

	function openAccept(pr: ProofRow) {
		const rem = Math.max(0, pr.invoice_total - pr.invoice_paid);
		acceptProof = pr;
		acceptForm = {
			amount: pr.claimed_amount && pr.claimed_amount <= rem ? pr.claimed_amount : rem,
			paid_at: todayIso(),
			method: 'transfer',
			reference: '',
			notes: ''
		};
	}

	async function submitAccept(e: SubmitEvent) {
		e.preventDefault();
		if (!acceptProof) return;
		busy = true;
		try {
			const res = await api<{ receipt_number: string }>(`/invoices/${acceptProof.invoice_id}/payments`, {
				method: 'POST',
				body: {
					amount: Number(acceptForm.amount),
					paid_at: acceptForm.paid_at,
					method: acceptForm.method,
					reference: acceptForm.reference,
					notes: acceptForm.notes,
					proof_id: acceptProof.id
				}
			});
			toast.ok(`Bukti diterima dan kuitansi ${res.receipt_number} dibuat`);
			acceptProof = null;
			await Promise.all([loadPayments(), loadProofs()]);
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal memverifikasi bukti');
		} finally {
			busy = false;
		}
	}

	async function doReject(reason: string) {
		if (!rejectTarget) return;
		busy = true;
		try {
			await api(`/proofs/${rejectTarget.id}/reject`, {
				method: 'POST',
				body: { review_note: reason }
			});
			toast.ok('Bukti ditandai ditolak');
			rejectTarget = null;
			await loadProofs();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menolak bukti');
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>Pembayaran — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Pembayaran</h1>
			<p class="page-sub">Buku kas masuk, kuitansi resmi, dan verifikasi bukti transfer penyewa</p>
		</div>
	</div>

	<div class="tabs">
		<button type="button" class="tab" class:active={tab === 'payments'} onclick={() => (tab = 'payments')}>
			Semua pembayaran
			<span class="tab-count">{total}</span>
		</button>
		<button type="button" class="tab" class:active={tab === 'proofs'} onclick={() => (tab = 'proofs')}>
			Verifikasi bukti
			<span class="tab-count">{pendingCount}</span>
		</button>
	</div>

	{#if tab === 'payments'}
		<div class="toolbar">
			<div class="toolbar-group">
				<div class="search-box">
					<span class="search-ico"><Icon name="search" size={16} /></span>
					<input
						class="input"
						placeholder="Cari kuitansi, tagihan, atau penyewa"
						bind:value={q}
						oninput={() => { page = 1; loadPayments(); }}
					/>
				</div>
				<select class="select" style="width:160px;height:36px" bind:value={method} onchange={() => { page = 1; loadPayments(); }}>
					<option value="">Semua metode</option>
					<option value="transfer">Transfer bank</option>
					<option value="qris">QRIS</option>
					<option value="cash">Tunai</option>
					<option value="other">Lainnya</option>
				</select>
				<select class="select" style="width:150px;height:36px" bind:value={status} onchange={() => { page = 1; loadPayments(); }}>
					<option value="">Semua status</option>
					<option value="active">Aktif</option>
					<option value="voided">Dibatalkan</option>
				</select>
				<input type="date" class="input" style="width:150px;height:36px" bind:value={from} onchange={() => { page = 1; loadPayments(); }} aria-label="Dari tanggal" />
				<input type="date" class="input" style="width:150px;height:36px" bind:value={to} onchange={() => { page = 1; loadPayments(); }} aria-label="Sampai tanggal" />
			</div>
		</div>

		<div class="card-flush">
			{#if loading}
				<div style="padding: var(--s-5)"><Skeleton height="240px" /></div>
			{:else if items.length === 0}
				<EmptyState icon="wallet" title="Belum ada catatan pembayaran" description="Catat pembayaran dari halaman detail tagihan." />
			{:else}
				<div class="table-wrap desktop-table">
					<table class="data">
						<thead>
							<tr>
								<th>Kuitansi</th>
								<th>Tanggal</th>
								<th>Penyewa</th>
								<th>Kamar</th>
								<th>Tagihan</th>
								<th>Metode</th>
								<th class="text-right">Nominal</th>
							</tr>
						</thead>
						<tbody>
							{#each items as p}
								<tr style={p.voided_at ? 'opacity:0.55;text-decoration:line-through' : ''}>
									<td><a href="/pembayaran/{p.id}" class="mono row-link">{p.receipt_number}</a></td>
									<td>{dateId(p.paid_at)}</td>
									<td>
										<div style="font-weight:500">{p.tenant_name}</div>
										<div class="muted" style="font-size:12px">{p.property_name}</div>
									</td>
									<td><RoomTag number={p.room_number} /></td>
									<td><a href="/tagihan/{p.invoice_id}" class="mono secondary">{p.invoice_number}</a></td>
									<td>{methodLabel(p.method)}</td>
									<td class="text-right mono" style="font-weight:500">{rupiah(p.amount)}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>

				<div class="mobile-list">
					{#each items as p}
						<a href="/pembayaran/{p.id}" class="mobile-row-card">
							<div class="mobile-row-top">
								<span style="font-weight:500">{p.tenant_name}</span>
								<span class="mono" style="font-weight:500">{rupiah(p.amount)}</span>
							</div>
							<div class="mobile-row-meta">
								<span>{methodLabel(p.method)} · {dateId(p.paid_at)}</span>
								<span class="mono">{p.receipt_number}</span>
							</div>
						</a>
					{/each}
				</div>

				<Pagination {page} {perPage} {total} onpage={(p) => { page = p; loadPayments(); }} />
			{/if}
		</div>
	{:else}
		{#if proofs.length === 0}
			<div class="card"><EmptyState icon="wallet" title="Belum ada bukti pembayaran masuk" /></div>
		{:else}
			<div class="proof-grid">
				{#each proofs as pr}
					{@const rem = Math.max(0, pr.invoice_total - pr.invoice_paid)}
					<div class="card proof-item">
						<div class="pi-top">
							<div>
								<div style="font-weight:500">{pr.tenant_name}</div>
								<div class="muted" style="font-size:12px">{pr.property_name} · Kamar {pr.room_number} · {periodId(pr.period)}</div>
							</div>
							<StatusBadge status={pr.status} />
						</div>
						<div class="pi-preview">
							{#if pr.mime.startsWith('image/')}
								<a href="/api/proofs/{pr.id}/file" target="_blank" rel="noopener">
									<img src="/api/proofs/{pr.id}/file" alt="Bukti bayar {pr.tenant_name}" />
								</a>
							{:else}
								<a href="/api/proofs/{pr.id}/file" target="_blank" rel="noopener" class="btn btn-secondary btn-sm">
									<Icon name="document" size={16} />
									<span>Buka PDF ({formatBytes(pr.size_bytes)})</span>
								</a>
							{/if}
						</div>
						<div class="pi-meta">
							<span class="muted">Tagihan <a href="/tagihan/{pr.invoice_id}" class="mono">{pr.invoice_number}</a></span>
							<span class="mono">Sisa {rupiah(rem)}</span>
						</div>
						<div class="muted truncate" style="font-size:12px">{pr.original_name} · {formatBytes(pr.size_bytes)}</div>
						{#if pr.claimed_amount}
							<div style="font-size:13px">Klaim transfer: <strong class="mono">{rupiah(pr.claimed_amount)}</strong></div>
						{/if}
						{#if pr.review_note}
							<div class="muted" style="font-size:12px">Catatan: {pr.review_note}</div>
						{/if}
						{#if pr.status === 'pending'}
							<div class="pi-actions">
								<button type="button" class="btn btn-danger btn-sm" onclick={() => (rejectTarget = pr)}>Tolak</button>
								<button type="button" class="btn btn-primary btn-sm" onclick={() => openAccept(pr)}>Terima & catat</button>
							</div>
						{/if}
					</div>
				{/each}
			</div>
		{/if}
	{/if}
</div>

<Modal open={!!acceptProof} title="Verifikasi bukti & catat pembayaran" subtitle={acceptProof ? `${acceptProof.tenant_name} · ${acceptProof.invoice_number}` : ''} width="sm" onclose={() => (acceptProof = null)}>
	<form id="accept-form" onsubmit={submitAccept} style="display:flex;flex-direction:column;gap:14px">
		<div class="field">
			<label for="af-amt">Nominal diterima (Rp)</label>
			<input id="af-amt" type="number" min="1" class="input mono" bind:value={acceptForm.amount} required />
		</div>
		<div class="field">
			<label for="af-date">Tanggal bayar</label>
			<input id="af-date" type="date" class="input" bind:value={acceptForm.paid_at} required />
		</div>
		<div class="field">
			<label for="af-met">Metode</label>
			<select id="af-met" class="select" bind:value={acceptForm.method}>
				<option value="transfer">Transfer bank</option>
				<option value="qris">QRIS</option>
				<option value="cash">Tunai</option>
				<option value="other">Lainnya</option>
			</select>
		</div>
		<div class="field">
			<label for="af-ref">Referensi mutasi (opsional)</label>
			<input id="af-ref" class="input mono" bind:value={acceptForm.reference} />
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (acceptProof = null)}>Batal</button>
		<button type="submit" form="accept-form" class="btn btn-primary" disabled={busy}>Simpan & terima</button>
	{/snippet}
</Modal>

<ConfirmDialog
	open={!!rejectTarget}
	title="Tolak bukti pembayaran"
	message="Penyewa akan mendapat notifikasi agar mengirimkan ulang bukti yang sesuai."
	confirmLabel="Tolak bukti"
	danger
	requireReason
	reasonLabel="Alasan penolakan"
	{busy}
	onconfirm={doReject}
	onclose={() => (rejectTarget = null)}
/>

<style>
	.row-link { font-weight: 500; }
	.row-link:hover { color: var(--accent-ink); text-decoration: underline; }
	.proof-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: var(--s-4); }
	.proof-item { display: flex; flex-direction: column; gap: var(--s-3); }
	.pi-top { display: flex; justify-content: space-between; align-items: flex-start; gap: var(--s-2); }
	.pi-preview {
		height: 140px;
		border-radius: var(--r-md);
		background: var(--bg);
		border: 1px solid var(--border);
		display: flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
	}
	.pi-preview img { width: 100%; height: 100%; object-fit: cover; }
	.pi-meta { display: flex; justify-content: space-between; font-size: 12px; }
	.pi-actions { display: grid; grid-template-columns: 1fr 1fr; gap: var(--s-2); margin-top: auto; padding-top: var(--s-2); border-top: 1px solid var(--border); }
</style>
