<script lang="ts">
	import { onMount } from 'svelte';
	import { page as pageStore } from '$app/state';
	import { api, qs, ApiError } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, dateTimeId, methodLabel, periodId, formatBytes, todayIso } from '$lib/format';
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

	type OnlineStats = {
		today_total: number;
		month_total: number;
		pending_count: number;
		failed_count: number;
		expired_count: number;
		refund_total: number;
		open_reconciliations: number;
		failed_webhooks?: number;
	};

	type OnlineRow = {
		id: number;
		invoice_id: number;
		invoice_number: string;
		tenant_name: string;
		room_number: string;
		property_name: string;
		provider: string;
		payment_method: string;
		bank_code: string | null;
		amount: number;
		provider_fee: number;
		total_amount: number;
		status: string;
		provider_reference: string;
		is_test: number;
		expires_at: string;
		paid_at: string | null;
		created_at: string;
		receipt_number: string | null;
	};

	type OnlineDetail = OnlineRow & {
		virtual_account_number: string | null;
		biller_code: string | null;
		provider_transaction_id: string | null;
		payment_id: number | null;
		automated_refund_supported?: boolean;
		webhooks: {
			id: number;
			provider_event_id: string;
			event_type: string;
			signature_verified: number;
			processing_status: string;
			attempt_count?: number;
			last_error?: string | null;
			received_at: string;
			error_message: string | null;
		}[];
		refunds: {
			id: number;
			provider_refund_ref: string | null;
			amount: number;
			reason: string;
			status: string;
			refund_method?: string;
			workflow_status?: string;
			destination_account?: string | null;
			created_at: string;
		}[];
	};

	type WebhookMonitorRow = {
		id: number;
		provider: string;
		provider_event_id: string;
		provider_reference: string | null;
		event_type: string;
		signature_verified: number;
		processing_status: string;
		attempt_count: number;
		last_error: string | null;
		next_retry_at: string | null;
		received_at: string;
		processed_at: string | null;
		dead_lettered_at: string | null;
	};

	type ReconRunRow = {
		id: number;
		started_at: string;
		finished_at: string | null;
		status: string;
		checked_count: number;
		mismatch_count: number;
	};

	type ReconRow = {
		id: number;
		invoice_id: number | null;
		payment_attempt_id: number | null;
		provider: string;
		provider_reference: string;
		discrepancy_type: string;
		expected_amount: number;
		actual_amount: number;
		status: string;
		notes: string | null;
		resolved_at: string | null;
		created_at: string;
	};

	let tab = $state<'payments' | 'online' | 'proofs' | 'reconciliation' | 'webhooks'>('payments');
	let items = $state<PaymentRow[]>([]);
	let proofs = $state<ProofRow[]>([]);
	let onlineStats = $state<OnlineStats | null>(null);
	let onlineItems = $state<OnlineRow[]>([]);
	let onlineTotal = $state(0);
	let onlinePage = $state(1);
	let onlineQ = $state('');
	let onlineStatus = $state('');
	let onlineMethod = $state('');
	let reconItems = $state<ReconRow[]>([]);
	let reconRuns = $state<ReconRunRow[]>([]);
	let webhookItems = $state<WebhookMonitorRow[]>([]);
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

	let detailTx = $state<OnlineDetail | null>(null);
	let refundTarget = $state<OnlineDetail | null>(null);
	let refundAmount = $state(0);
	let refundDest = $state('');
	let refundReason = $state('');
	let completeRefundTarget = $state<{ id: number; amount: number } | null>(null);
	let resolveTarget = $state<ReconRow | null>(null);
	let busy = $state(false);

	const attemptStatusMap: Record<string, { label: string; badge: string }> = {
		created: { label: 'Dibuat', badge: 'neutral' },
		pending_provider: { label: 'Menghubungi provider', badge: 'pending' },
		creation_unknown: { label: 'Status tidak pasti', badge: 'overdue' },
		pending: { label: 'Menunggu', badge: 'pending' },
		succeeded: { label: 'Berhasil', badge: 'paid' },
		failed: { label: 'Gagal', badge: 'overdue' },
		expired: { label: 'Kedaluwarsa', badge: 'neutral' },
		cancelled: { label: 'Dibatalkan', badge: 'neutral' },
		refunded: { label: 'Refund', badge: 'pending' }
	};

	const reconLabel: Record<string, string> = {
		late_payment_after_expiry: 'Bayar setelah kedaluwarsa',
		overpayment_conflict: 'Konflik lebih bayar',
		amount_mismatch: 'Nominal tidak cocok',
		status_mismatch: 'Status tidak cocok',
		orphan_webhook: 'Webhook tanpa transaksi'
	};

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
		try {
			proofs = await api<ProofRow[]>('/proofs');
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat bukti pembayaran');
		}
	}

	async function loadOnline() {
		try {
			const res = await api<{ stats: OnlineStats; items: OnlineRow[]; total: number }>(
				'/owner/payments' + qs({ q: onlineQ, status: onlineStatus, method: onlineMethod, page: onlinePage, per_page: perPage })
			);
			onlineStats = res.stats;
			onlineItems = res.items;
			onlineTotal = res.total;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat transaksi online');
		}
	}

	async function loadRecon() {
		try {
			const [res, runs] = await Promise.all([
				api<{ items: ReconRow[] }>('/owner/payments/reconciliation?per_page=50'),
				api<ReconRunRow[]>('/owner/reconciliation/runs')
			]);
			reconItems = res.items;
			reconRuns = runs;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat rekonsiliasi');
		}
	}

	async function loadWebhooks() {
		if (!auth.isOwner) return;
		try {
			const res = await api<{ items: WebhookMonitorRow[] }>('/owner/webhooks?per_page=50');
			webhookItems = res.items;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat log webhook');
		}
	}

	async function runReconSweep() {
		busy = true;
		try {
			const r = await api<{ checked_count: number; mismatch_count: number }>('/owner/reconciliation/run', { method: 'POST' });
			toast.ok(`Rekonsiliasi selesai: ${r.checked_count} diperiksa, ${r.mismatch_count} selisih`);
			await Promise.all([loadRecon(), loadOnline()]);
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menjalankan rekonsiliasi');
		} finally {
			busy = false;
		}
	}

	async function retryWebhook(id: number) {
		busy = true;
		try {
			await api(`/owner/webhooks/${id}/retry`, { method: 'POST' });
			toast.ok('Webhook berhasil diproses ulang');
			await Promise.all([loadWebhooks(), loadOnline()]);
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal memproses ulang webhook');
		} finally {
			busy = false;
		}
	}

	onMount(() => {
		const t = pageStore.url.searchParams.get('tab');
		if (t === 'proofs' || t === 'online' || t === 'reconciliation' || t === 'webhooks') tab = t;
		loadPayments();
		loadProofs();
		loadOnline();
		loadRecon();
		loadWebhooks();
	});

	const pendingCount = $derived(proofs.filter((p) => p.status === 'pending').length);
	const openReconCount = $derived(reconItems.filter((r) => r.status === 'open').length);
	const failedWebhookCount = $derived(
		webhookItems.filter((w) => ['retryable', 'failed_permanent', 'failed'].includes(w.processing_status)).length
	);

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

	async function openOnlineDetail(id: number) {
		try {
			detailTx = await api<OnlineDetail>(`/owner/payments/${id}`);
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal memuat detail transaksi');
		}
	}

	async function syncTx(id: number) {
		busy = true;
		try {
			await api(`/owner/payments/${id}/sync`, { method: 'POST' });
			toast.ok('Status transaksi disinkronkan');
			await Promise.all([loadOnline(), openOnlineDetail(id)]);
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menyinkronkan');
		} finally {
			busy = false;
		}
	}

	async function submitRefundForm(e: SubmitEvent) {
		e.preventDefault();
		if (!refundTarget) return;
		busy = true;
		try {
			const res = await api<{ workflow_status?: string }>(`/owner/payments/${refundTarget.id}/refund`, {
				method: 'POST',
				body: {
					amount: Number(refundAmount || refundTarget.amount),
					reason: refundReason.trim(),
					destination_account: refundDest.trim() || undefined
				}
			});
			toast.ok(
				res.workflow_status === 'manual_processing'
					? 'Permintaan refund manual dicatat'
					: 'Refund berhasil diproses'
			);
			const id = refundTarget.id;
			refundTarget = null;
			refundDest = '';
			refundReason = '';
			await Promise.all([loadOnline(), openOnlineDetail(id)]);
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal memproses refund');
		} finally {
			busy = false;
		}
	}

	async function doCompleteManualRefund(reference: string) {
		if (!completeRefundTarget) return;
		busy = true;
		try {
			await api(`/owner/refunds/${completeRefundTarget.id}/complete`, {
				method: 'POST',
				body: { reference }
			});
			toast.ok('Refund manual ditandai selesai');
			completeRefundTarget = null;
			if (detailTx) await openOnlineDetail(detailTx.id);
			await loadOnline();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menyelesaikan refund manual');
		} finally {
			busy = false;
		}
	}

	async function doResolveRecon(notes: string) {
		if (!resolveTarget) return;
		busy = true;
		try {
			await api(`/owner/payments/reconciliation/${resolveTarget.id}/resolve`, {
				method: 'POST',
				body: { status: 'resolved', notes }
			});
			toast.ok('Rekonsiliasi ditandai selesai');
			resolveTarget = null;
			await Promise.all([loadRecon(), loadOnline()]);
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menyelesaikan rekonsiliasi');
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
			<p class="page-sub">Buku kas masuk, transaksi QRIS & Virtual Account, verifikasi bukti transfer, dan rekonsiliasi</p>
		</div>
	</div>

	<div class="tabs">
		<button type="button" class="tab" class:active={tab === 'payments'} onclick={() => (tab = 'payments')}>
			Semua pembayaran <span class="tab-count">{total}</span>
		</button>
		<button type="button" class="tab" class:active={tab === 'online'} onclick={() => { tab = 'online'; loadOnline(); }}>
			Transaksi online <span class="tab-count">{onlineTotal}</span>
		</button>
		<button type="button" class="tab" class:active={tab === 'proofs'} onclick={() => { tab = 'proofs'; loadProofs(); }}>
			Verifikasi bukti <span class="tab-count">{pendingCount}</span>
		</button>
		<button type="button" class="tab" class:active={tab === 'reconciliation'} onclick={() => { tab = 'reconciliation'; loadRecon(); }}>
			Rekonsiliasi <span class="tab-count">{openReconCount}</span>
		</button>
		{#if auth.isOwner}
			<button type="button" class="tab" class:active={tab === 'webhooks'} onclick={() => { tab = 'webhooks'; loadWebhooks(); }}>
				Webhook <span class="tab-count">{failedWebhookCount}</span>
			</button>
		{/if}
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
					<option value="qris">QRIS</option>
					<option value="transfer">Transfer bank</option>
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
	{:else if tab === 'online'}
		{#if onlineStats}
			<div class="on-kpis">
				<div class="card on-kpi"><span class="muted">Berhasil hari ini</span><strong class="mono">{rupiah(onlineStats.today_total)}</strong></div>
				<div class="card on-kpi"><span class="muted">Berhasil bulan ini</span><strong class="mono">{rupiah(onlineStats.month_total)}</strong></div>
				<div class="card on-kpi"><span class="muted">Menunggu</span><strong class="num">{onlineStats.pending_count}</strong></div>
				<div class="card on-kpi"><span class="muted">Gagal / kedaluwarsa</span><strong class="num">{onlineStats.failed_count + onlineStats.expired_count}</strong></div>
				<div class="card on-kpi"><span class="muted">Total refund</span><strong class="mono">{rupiah(onlineStats.refund_total)}</strong></div>
			</div>
		{/if}

		<div class="toolbar">
			<div class="toolbar-group">
				<div class="search-box">
					<span class="search-ico"><Icon name="search" size={16} /></span>
					<input class="input" placeholder="Cari referensi, tagihan, penyewa" bind:value={onlineQ} oninput={() => { onlinePage = 1; loadOnline(); }} />
				</div>
				<select class="select" style="width:160px;height:36px" bind:value={onlineMethod} onchange={() => { onlinePage = 1; loadOnline(); }}>
					<option value="">Semua metode</option>
					<option value="qris">QRIS Dinamis</option>
					<option value="bank_transfer">Virtual Account</option>
				</select>
				<select class="select" style="width:170px;height:36px" bind:value={onlineStatus} onchange={() => { onlinePage = 1; loadOnline(); }}>
					<option value="">Semua status</option>
					<option value="pending_provider">Menghubungi provider</option>
					<option value="creation_unknown">Status tidak pasti</option>
					<option value="pending">Menunggu</option>
					<option value="succeeded">Berhasil</option>
					<option value="expired">Kedaluwarsa</option>
					<option value="failed">Gagal</option>
					<option value="cancelled">Dibatalkan</option>
					<option value="refunded">Refund</option>
				</select>
			</div>
		</div>

		<div class="card-flush">
			{#if onlineItems.length === 0}
				<EmptyState icon="card" title="Belum ada transaksi online" description="Transaksi QRIS Dinamis dan Virtual Account dari portal penyewa akan tampil di sini." />
			{:else}
				<div class="table-wrap desktop-table">
					<table class="data">
						<thead>
							<tr>
								<th>Referensi</th>
								<th>Penyewa</th>
								<th>Metode</th>
								<th>Provider</th>
								<th class="text-right">Nominal</th>
								<th>Status</th>
								<th>Dibuat</th>
							</tr>
						</thead>
						<tbody>
							{#each onlineItems as tx}
								{@const sm = attemptStatusMap[tx.status] ?? { label: tx.status, badge: 'neutral' }}
								<tr>
									<td>
										<button type="button" class="link-btn mono" onclick={() => openOnlineDetail(tx.id)}>{tx.provider_reference}</button>
										{#if tx.is_test === 1}<span class="sandbox-tag mono">TEST</span>{/if}
									</td>
									<td>
										<div style="font-weight:500">{tx.tenant_name}</div>
										<div class="muted mono" style="font-size:12px">{tx.invoice_number} · {tx.room_number}</div>
									</td>
									<td>{tx.payment_method === 'qris' ? 'QRIS' : `VA ${tx.bank_code?.toUpperCase() ?? ''}`}</td>
									<td class="secondary mono" style="font-size:12px">{tx.provider}</td>
									<td class="text-right mono" style="font-weight:500">{rupiah(tx.total_amount)}</td>
									<td><StatusBadge status={sm.badge} label={sm.label} /></td>
									<td class="secondary" style="font-size:12px">{dateTimeId(tx.created_at)}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
				<div class="mobile-list">
					{#each onlineItems as tx}
						{@const sm = attemptStatusMap[tx.status] ?? { label: tx.status, badge: 'neutral' }}
						<button type="button" class="mobile-row-card" style="width:100%;border:0;text-align:left" onclick={() => openOnlineDetail(tx.id)}>
							<div class="mobile-row-top">
								<span style="font-weight:500">{tx.tenant_name}</span>
								<StatusBadge status={sm.badge} label={sm.label} />
							</div>
							<div class="mobile-row-meta">
								<span class="mono">{tx.payment_method === 'qris' ? 'QRIS' : `VA ${tx.bank_code?.toUpperCase() ?? ''}`}</span>
								<span class="mono">{rupiah(tx.total_amount)}</span>
							</div>
						</button>
					{/each}
				</div>
				<Pagination page={onlinePage} {perPage} total={onlineTotal} onpage={(p) => { onlinePage = p; loadOnline(); }} />
			{/if}
		</div>
	{:else if tab === 'proofs'}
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
	{:else if tab === 'reconciliation'}
		<div class="toolbar">
			<div class="secondary" style="font-size:13px">
				{#if reconRuns.length > 0}
					Rekonsiliasi terakhir: <strong>{dateTimeId(reconRuns[0].started_at)}</strong> ({reconRuns[0].checked_count} diperiksa, {reconRuns[0].mismatch_count} selisih)
				{:else}
					Belum ada riwayat rekonsiliasi otomatis.
				{/if}
			</div>
			{#if auth.isOwner}
				<button type="button" class="btn btn-secondary btn-sm" onclick={runReconSweep} disabled={busy}>
					<Icon name="refresh" size={14} />
					<span>Jalankan rekonsiliasi</span>
				</button>
			{/if}
		</div>
		<div class="card-flush">
			{#if reconItems.length === 0}
				<EmptyState icon="check" title="Tidak ada selisih rekonsiliasi" description="Semua transaksi gateway cocok dengan saldo tagihan." />
			{:else}
				<div class="table-wrap">
					<table class="data">
						<thead>
							<tr>
								<th>Referensi</th>
								<th>Jenis selisih</th>
								<th class="text-right">Diharapkan</th>
								<th class="text-right">Diterima</th>
								<th>Status</th>
								<th class="text-right">Aksi</th>
							</tr>
						</thead>
						<tbody>
							{#each reconItems as rc}
								<tr>
									<td class="mono">{rc.provider_reference}</td>
									<td>
										<div style="font-weight:500">{reconLabel[rc.discrepancy_type] ?? rc.discrepancy_type}</div>
										{#if rc.notes}<div class="muted" style="font-size:12px;max-width:340px">{rc.notes}</div>{/if}
									</td>
									<td class="text-right mono">{rupiah(rc.expected_amount)}</td>
									<td class="text-right mono">{rupiah(rc.actual_amount)}</td>
									<td><StatusBadge status={rc.status === 'open' ? 'overdue' : 'paid'} label={rc.status === 'open' ? 'Terbuka' : 'Selesai'} /></td>
									<td class="text-right">
										{#if rc.status === 'open' && auth.isOwner}
											<button type="button" class="btn btn-secondary btn-sm" onclick={() => (resolveTarget = rc)}>Selesaikan</button>
										{/if}
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			{/if}
		</div>
	{:else if tab === 'webhooks' && auth.isOwner}
		<div class="card-flush">
			{#if webhookItems.length === 0}
				<EmptyState icon="check" title="Belum ada event webhook" description="Riwayat notifikasi dari payment gateway dan retry gagal akan tampil di sini." />
			{:else}
				<div class="table-wrap">
					<table class="data">
						<thead>
							<tr>
								<th>Event ID</th>
								<th>Referensi</th>
								<th>Status</th>
								<th>Percobaan</th>
								<th>Diterima</th>
								<th class="text-right">Aksi</th>
							</tr>
						</thead>
						<tbody>
							{#each webhookItems as wh}
								<tr>
									<td>
										<div class="mono" style="font-size:12px">{wh.provider_event_id}</div>
										<div class="muted" style="font-size:11px">{wh.event_type} · {wh.signature_verified === 1 ? 'Signature valid' : 'Tidak valid'}</div>
									</td>
									<td class="mono" style="font-size:12px">{wh.provider_reference ?? '-'}</td>
									<td>
										<StatusBadge
											status={wh.processing_status === 'processed' ? 'paid' : wh.processing_status === 'retryable' ? 'pending' : 'overdue'}
											label={wh.processing_status}
										/>
										{#if wh.last_error}<div class="muted" style="font-size:11px;max-width:260px">{wh.last_error}</div>{/if}
									</td>
									<td class="mono">{wh.attempt_count}x</td>
									<td class="secondary" style="font-size:12px">{dateTimeId(wh.received_at)}</td>
									<td class="text-right">
										{#if wh.signature_verified === 1 && ['retryable', 'failed_permanent', 'failed'].includes(wh.processing_status)}
											<button type="button" class="btn btn-secondary btn-sm" onclick={() => retryWebhook(wh.id)} disabled={busy}>
												Ulangi
											</button>
										{/if}
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			{/if}
		</div>
	{/if}
</div>

<!-- Online Transaction Detail Modal -->
<Modal open={!!detailTx} title="Detail transaksi online" subtitle={detailTx?.provider_reference ?? ''} width="lg" onclose={() => (detailTx = null)}>
	{#if detailTx}
		{@const sm = attemptStatusMap[detailTx.status] ?? { label: detailTx.status, badge: 'neutral' }}
		<div style="display:flex;flex-direction:column;gap:16px">
			<div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px">
				<StatusBadge status={sm.badge} label={sm.label} />
				<div style="display:flex;gap:8px">
					<button type="button" class="btn btn-secondary btn-sm" onclick={() => detailTx && syncTx(detailTx.id)} disabled={busy}>
						<Icon name="refresh" size={14} />
						<span>Sinkronkan</span>
					</button>
					{#if auth.isOwner && detailTx.status === 'succeeded'}
						<button type="button" class="btn btn-danger btn-sm" onclick={() => { refundTarget = detailTx; refundAmount = detailTx?.amount ?? 0; }}>
							Refund
						</button>
					{/if}
				</div>
			</div>

			<dl class="d-kv">
				<dt>Provider</dt><dd class="mono">{detailTx.provider}{detailTx.is_test === 1 ? ' (sandbox)' : ''}</dd>
				<dt>ID transaksi</dt><dd class="mono">{detailTx.provider_transaction_id ?? '-'}</dd>
				<dt>Metode</dt><dd>{detailTx.payment_method === 'qris' ? 'QRIS Dinamis' : `Virtual Account ${detailTx.bank_code?.toUpperCase() ?? ''}`}</dd>
				{#if detailTx.virtual_account_number}
					<dt>No. Virtual Account</dt><dd class="mono">{detailTx.virtual_account_number}</dd>
				{/if}
				<dt>Nominal / Biaya / Total</dt>
				<dd class="mono">{rupiah(detailTx.amount)} / {rupiah(detailTx.provider_fee)} / <strong>{rupiah(detailTx.total_amount)}</strong></dd>
				<dt>Kuitansi</dt><dd class="mono">{detailTx.receipt_number ?? '-'}</dd>
				<dt>Kedaluwarsa</dt><dd>{dateTimeId(detailTx.expires_at)}</dd>
				<dt>Dibayar pada</dt><dd>{detailTx.paid_at ? dateTimeId(detailTx.paid_at) : '-'}</dd>
			</dl>

			<div>
				<h3 style="margin-bottom:8px">Log webhook ({detailTx.webhooks.length})</h3>
				{#if detailTx.webhooks.length === 0}
					<p class="muted" style="font-size:13px">Belum ada event webhook diterima.</p>
				{:else}
					<div class="wh-list">
						{#each detailTx.webhooks as wh}
							<div class="wh-row">
								<span class="mono" style="font-size:12px">{wh.event_type} · {wh.processing_status}</span>
								<span class="muted" style="font-size:12px">{wh.signature_verified === 1 ? 'Signature valid' : 'Tidak valid'} · {dateTimeId(wh.received_at)}</span>
							</div>
						{/each}
					</div>
				{/if}
			</div>

			{#if detailTx.refunds.length > 0}
				<div>
					<h3 style="margin-bottom:8px">Riwayat refund</h3>
					<div class="wh-list">
						{#each detailTx.refunds as rf}
							<div class="wh-row">
								<div>
									<span class="mono" style="font-size:12px">{rupiah(rf.amount)} ({rf.workflow_status ?? rf.status})</span>
									<div class="muted" style="font-size:11px">{rf.reason}{rf.destination_account ? ` · Ke: ${rf.destination_account}` : ''}</div>
								</div>
								{#if auth.isOwner && rf.workflow_status === 'manual_processing'}
									<button type="button" class="btn btn-primary btn-sm" onclick={() => (completeRefundTarget = { id: rf.id, amount: rf.amount })}>
										Selesaikan refund manual
									</button>
								{/if}
							</div>
						{/each}
					</div>
				</div>
			{/if}
		</div>
	{/if}
</Modal>

<Modal open={!!acceptProof} title="Verifikasi bukti & catat pembayaran" subtitle={acceptProof ? `${acceptProof.tenant_name} · ${acceptProof.invoice_number}` : ''} width="sm" onclose={() => (acceptProof = null)}>
	<form id="accept-form" onsubmit={submitAccept} style="display:flex;flex-direction:column;gap:14px">
		<div class="field"><label for="af-amt">Nominal diterima (Rp)</label><input id="af-amt" type="number" min="1" class="input mono" bind:value={acceptForm.amount} required /></div>
		<div class="field"><label for="af-date">Tanggal bayar</label><input id="af-date" type="date" class="input" bind:value={acceptForm.paid_at} required /></div>
		<div class="field">
			<label for="af-met">Metode</label>
			<select id="af-met" class="select" bind:value={acceptForm.method}>
				<option value="transfer">Transfer bank</option>
				<option value="qris">QRIS</option>
				<option value="cash">Tunai</option>
				<option value="other">Lainnya</option>
			</select>
		</div>
		<div class="field"><label for="af-ref">Referensi mutasi (opsional)</label><input id="af-ref" class="input mono" bind:value={acceptForm.reference} /></div>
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

<Modal
	open={!!refundTarget}
	title={refundTarget?.automated_refund_supported === false ? 'Ajukan refund manual (VA)' : 'Proses refund transaksi'}
	subtitle={refundTarget?.provider_reference ?? ''}
	width="sm"
	onclose={() => { refundTarget = null; refundDest = ''; refundReason = ''; }}
>
	{#if refundTarget}
		<form id="refund-form" onsubmit={submitRefundForm} style="display:flex;flex-direction:column;gap:14px">
			<p class="secondary" style="font-size:13px">
				{#if refundTarget.automated_refund_supported === false}
					Virtual Account tidak mendukung refund otomatis melalui Midtrans. Permintaan akan dicatat berstatus <span class="mono">manual_processing</span> hingga transfer balik dikonfirmasi.
				{:else}
					Pembayaran asli tetap disimpan untuk jejak audit dan saldo tagihan akan dibuka kembali sebesar nominal refund.
				{/if}
			</p>
			<div class="field">
				<label for="rf-amt">Nominal refund (Rp)</label>
				<input id="rf-amt" type="number" min="1" max={refundTarget.amount} class="input mono" bind:value={refundAmount} required />
			</div>
			{#if refundTarget.automated_refund_supported === false}
				<div class="field">
					<label for="rf-dest">Rekening tujuan pengembalian</label>
					<input id="rf-dest" class="input" placeholder="Contoh: BCA 1234567890 a.n. Budi" bind:value={refundDest} required />
				</div>
			{/if}
			<div class="field">
				<label for="rf-reason">Alasan refund</label>
				<textarea id="rf-reason" class="textarea" rows="2" bind:value={refundReason} required></textarea>
			</div>
		</form>
	{/if}
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => { refundTarget = null; refundDest = ''; refundReason = ''; }}>Batal</button>
		<button type="submit" form="refund-form" class="btn btn-danger" disabled={busy}>
			{refundTarget?.automated_refund_supported === false ? 'Catat refund manual' : 'Proses refund'}
		</button>
	{/snippet}
</Modal>

<ConfirmDialog
	open={!!completeRefundTarget}
	title="Selesaikan refund manual"
	message={completeRefundTarget ? `Masukkan nomor referensi transfer bank pengembalian dana sebesar ${rupiah(completeRefundTarget.amount)}.` : ''}
	confirmLabel="Tandai selesai"
	requireReason
	reasonLabel="Nomor referensi transfer"
	{busy}
	onconfirm={doCompleteManualRefund}
	onclose={() => (completeRefundTarget = null)}
/>

<ConfirmDialog
	open={!!resolveTarget}
	title="Selesaikan rekonsiliasi"
	message={resolveTarget ? `Catat penyelesaian untuk selisih ${resolveTarget.provider_reference}.` : ''}
	confirmLabel="Tandai selesai"
	requireReason
	reasonLabel="Catatan penyelesaian"
	{busy}
	onconfirm={doResolveRecon}
	onclose={() => (resolveTarget = null)}
/>

<style>
	.row-link, .link-btn { font-weight: 500; border: 0; background: transparent; padding: 0; color: var(--text); }
	.row-link:hover, .link-btn:hover { color: var(--accent-ink); text-decoration: underline; }
	.sandbox-tag { font-size: 10px; margin-left: 6px; padding: 1px 5px; border-radius: 4px; background: var(--pending-soft); color: var(--pending); }
	.on-kpis { display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); gap: var(--s-3); margin-bottom: var(--s-4); }
	.on-kpi { padding: var(--s-4); display: flex; flex-direction: column; gap: 4px; font-size: 12px; }
	.on-kpi strong { font-size: 18px; font-weight: 500; }
	.d-kv { display: grid; grid-template-columns: 160px 1fr; gap: 8px 16px; font-size: 13px; margin: 0; }
	.d-kv dt { color: var(--text-muted); }
	.d-kv dd { margin: 0; }
	.wh-list { display: flex; flex-direction: column; gap: 6px; }
	.wh-row { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 8px 10px; background: var(--bg); border: 1px solid var(--border); border-radius: 8px; flex-wrap: wrap; }
	.proof-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: var(--s-4); }
	.proof-item { display: flex; flex-direction: column; gap: var(--s-3); }
	.pi-top { display: flex; justify-content: space-between; align-items: flex-start; gap: var(--s-2); }
	.pi-preview { height: 140px; border-radius: var(--r-md); background: var(--bg); border: 1px solid var(--border); display: flex; align-items: center; justify-content: center; overflow: hidden; }
	.pi-preview img { width: 100%; height: 100%; object-fit: cover; }
	.pi-meta { display: flex; justify-content: space-between; font-size: 12px; }
	.pi-actions { display: grid; grid-template-columns: 1fr 1fr; gap: var(--s-2); margin-top: auto; padding-top: var(--s-2); border-top: 1px solid var(--border); }
	@media (max-width: 1024px) { .on-kpis { grid-template-columns: repeat(2, 1fr); } }
</style>
