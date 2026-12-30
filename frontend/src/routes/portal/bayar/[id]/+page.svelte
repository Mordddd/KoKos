<script lang="ts">
	import { onMount, onDestroy } from 'svelte';
	import { page } from '$app/state';
	import { api, ApiError } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, periodId, methodLabel } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import QrCode from '$lib/components/QrCode.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type BankOption = { code: string; name: string; fee: number; instructions: string[] };
	type PaymentMethods = {
		provider: string;
		environment: 'sandbox' | 'production';
		is_sandbox: boolean;
		is_sandbox_sim: boolean;
		enable_qris: boolean;
		enable_bank_transfer: boolean;
		enable_manual_transfer: boolean;
		qris_fee: number;
		default_expiry_minutes: number;
		supported_banks: BankOption[];
		manual_transfer: {
			bank_name: string | null;
			account_holder: string | null;
			account_number: string | null;
			instructions: string | null;
			fallback_info: string | null;
		};
	};

	type Attempt = {
		id: number;
		invoice_id: number;
		provider: string;
		payment_method: 'qris' | 'bank_transfer';
		bank_code: string | null;
		amount: number;
		provider_fee: number;
		total_amount: number;
		status:
			| 'created'
			| 'pending_provider'
			| 'creation_unknown'
			| 'pending'
			| 'succeeded'
			| 'failed'
			| 'expired'
			| 'cancelled'
			| 'refunded';
		provider_reference: string;
		merchant_name: string | null;
		qr_payload: string | null;
		qr_image_url: string | null;
		virtual_account_number: string | null;
		biller_code: string | null;
		instructions: string[];
		is_test: boolean;
		expires_at: string;
		remaining_seconds: number;
		paid_at: string | null;
		payment_id: number | null;
		receipt_number: string | null;
	};

	type InvDetail = {
		invoice: {
			id: number;
			number: string;
			property_name: string;
			room_number: string;
			period: string;
			due_date: string;
			total: number;
			paid: number;
			status: string;
			state: string;
		};
	};

	const invId = $derived(Number(page.params.id));

	let loading = $state(true);
	let inv = $state<InvDetail['invoice'] | null>(null);
	let methods = $state<PaymentMethods | null>(null);
	let activeAttempt = $state<Attempt | null>(null);

	let selectedMethod = $state<'qris' | 'bank_transfer' | 'manual'>('qris');
	let selectedBank = $state('bca');
	let payAmount = $state(0);
	let busy = $state(false);
	let copiedKey = $state('');

	// Manual upload state
	let manualFile = $state<File | null>(null);
	let manualSuccess = $state(false);

	// Live countdown & polling
	let countdown = $state(0);
	let checking = $state(false);
	let countdownTimer: ReturnType<typeof setInterval> | null = null;
	let pollTimer: ReturnType<typeof setInterval> | null = null;

	const remaining = $derived(inv ? Math.max(0, inv.total - inv.paid) : 0);
	const selectedFee = $derived.by(() => {
		if (!methods || selectedMethod === 'manual') return 0;
		if (selectedMethod === 'qris') return methods.qris_fee;
		return methods.supported_banks.find((b) => b.code === selectedBank)?.fee ?? 0;
	});
	const grandTotal = $derived(Math.max(0, Number(payAmount || 0)) + selectedFee);

	function stopTimers() {
		if (countdownTimer) {
			clearInterval(countdownTimer);
			countdownTimer = null;
		}
		if (pollTimer) {
			clearInterval(pollTimer);
			pollTimer = null;
		}
	}

	function startTimers() {
		stopTimers();
		if (
			!activeAttempt ||
			!['pending', 'created', 'pending_provider', 'creation_unknown'].includes(activeAttempt.status)
		) {
			return;
		}
		countdown = Math.max(0, activeAttempt.remaining_seconds);
		countdownTimer = setInterval(() => {
			if (countdown > 0) countdown -= 1;
			else if (activeAttempt && activeAttempt.status === 'pending') {
				checkStatus();
			}
		}, 1000);
		pollTimer = setInterval(() => {
			if (document.hidden) return;
			if (
				activeAttempt &&
				['pending', 'created', 'pending_provider', 'creation_unknown'].includes(activeAttempt.status)
			) {
				checkStatus();
			}
		}, 4000);
	}

	function intentStorageKey(invoiceId: number, method: string, bank: string, amount: number): string {
		return `kokos_idem_${invoiceId}_${method}_${method === 'bank_transfer' ? bank : 'na'}_${amount}`;
	}

	function getOrCreateStableIdemKey(invoiceId: number, method: string, bank: string, amount: number): string {
		const storageKey = intentStorageKey(invoiceId, method, bank, amount);
		try {
			const existing = sessionStorage.getItem(storageKey);
			if (existing) return existing;
			const rand =
				typeof crypto !== 'undefined' && 'randomUUID' in crypto
					? crypto.randomUUID()
					: `${Math.random().toString(36).slice(2)}${Math.random().toString(36).slice(2)}`;
			const created = `ui-${invoiceId}-${rand}`;
			sessionStorage.setItem(storageKey, created);
			return created;
		} catch {
			return `ui-${invoiceId}-${method}-${amount}`;
		}
	}

	function clearIntentIdemKeys(invoiceId: number) {
		try {
			const prefix = `kokos_idem_${invoiceId}_`;
			for (let i = sessionStorage.length - 1; i >= 0; i--) {
				const k = sessionStorage.key(i);
				if (k && k.startsWith(prefix)) sessionStorage.removeItem(k);
			}
		} catch {
			// ignore storage restrictions
		}
	}

	async function loadAll() {
		loading = true;
		try {
			const [invRes, metRes, attempts] = await Promise.all([
				api<InvDetail>(`/invoices/${invId}`),
				api<PaymentMethods>('/payments/methods'),
				api<Attempt[]>(`/invoices/${invId}/payment-attempts`)
			]);
			inv = invRes.invoice;
			methods = metRes;
			payAmount = Math.max(0, invRes.invoice.total - invRes.invoice.paid);
			if (metRes.supported_banks.length > 0) {
				selectedBank = metRes.supported_banks[0].code;
			}
			if (!metRes.enable_qris && metRes.enable_bank_transfer) {
				selectedMethod = 'bank_transfer';
			} else if (!metRes.enable_qris && !metRes.enable_bank_transfer) {
				selectedMethod = 'manual';
			}
			const open = attempts.find((a) =>
				['pending', 'created', 'pending_provider', 'creation_unknown'].includes(a.status)
			);
			if (open) {
				activeAttempt = open;
				startTimers();
			}
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat halaman pembayaran');
		} finally {
			loading = false;
		}
	}

	onMount(loadAll);
	onDestroy(stopTimers);

	async function createOnlinePayment() {
		if (!inv || selectedMethod === 'manual') return;
		busy = true;
		try {
			const idemKey = getOrCreateStableIdemKey(inv.id, selectedMethod, selectedBank, Number(payAmount));
			const res = await api<Attempt>(`/invoices/${inv.id}/payment-attempts`, {
				method: 'POST',
				body: {
					payment_method: selectedMethod,
					bank_code: selectedMethod === 'bank_transfer' ? selectedBank : undefined,
					amount: Number(payAmount),
					idempotency_key: idemKey
				}
			});
			activeAttempt = res;
			startTimers();
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal membuat transaksi pembayaran');
		} finally {
			busy = false;
		}
	}

	async function checkStatus() {
		if (!activeAttempt || checking) return;
		checking = true;
		try {
			const st = await api<{
				status: Attempt['status'];
				paid_at: string | null;
				remaining_seconds: number;
				payment_id: number | null;
				receipt_number: string | null;
			}>(`/payment-attempts/${activeAttempt.id}/status`);
			activeAttempt = {
				...activeAttempt,
				status: st.status,
				paid_at: st.paid_at,
				remaining_seconds: st.remaining_seconds,
				payment_id: st.payment_id,
				receipt_number: st.receipt_number
			};
			countdown = Math.max(0, st.remaining_seconds);
			if (!['pending', 'created', 'pending_provider', 'creation_unknown'].includes(st.status)) {
				stopTimers();
				clearIntentIdemKeys(invId);
				if (st.status === 'succeeded') {
					toast.ok('Pembayaran berhasil diverifikasi');
					const invRes = await api<InvDetail>(`/invoices/${invId}`);
					inv = invRes.invoice;
				}
			}
		} catch {
			// quiet during background polling
		} finally {
			checking = false;
		}
	}

	async function cancelCurrent() {
		if (!activeAttempt) return;
		busy = true;
		try {
			await api(`/payment-attempts/${activeAttempt.id}/cancel`, { method: 'POST' });
			stopTimers();
			clearIntentIdemKeys(invId);
			activeAttempt = null;
			toast.ok('Transaksi dibatalkan. Anda dapat memilih metode lain.');
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal membatalkan transaksi');
		} finally {
			busy = false;
		}
	}

	async function simulateSandbox(event: 'succeeded' | 'failed' | 'expired') {
		if (!activeAttempt) return;
		busy = true;
		try {
			await api('/sandbox/simulate-webhook', {
				method: 'POST',
				body: { attempt_id: activeAttempt.id, event }
			});
			await checkStatus();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Simulasi webhook gagal');
		} finally {
			busy = false;
		}
	}

	async function submitManualProof(e: SubmitEvent) {
		e.preventDefault();
		if (!manualFile || !inv) return;
		busy = true;
		try {
			const fd = new FormData();
			fd.append('file', manualFile);
			fd.append('claimed_amount', String(payAmount));
			await api(`/invoices/${inv.id}/proofs`, { method: 'POST', formData: fd });
			manualSuccess = true;
			manualFile = null;
			toast.ok('Bukti transfer terkirim. Menunggu verifikasi pengelola.');
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal mengunggah bukti');
		} finally {
			busy = false;
		}
	}

	async function copyText(val: string, key: string) {
		await navigator.clipboard.writeText(val);
		copiedKey = key;
		toast.ok('Berhasil disalin');
		setTimeout(() => {
			if (copiedKey === key) copiedKey = '';
		}, 1800);
	}

	function formatCountdown(secs: number): string {
		const m = Math.floor(secs / 60);
		const s = secs % 60;
		return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
	}
</script>

<svelte:head>
	<title>Pembayaran {inv?.number ?? ''} — Kosan</title>
</svelte:head>

<div class="enter pay-wrap">
	<a href="/portal/tagihan/{invId}" class="back-link no-print">
		<Icon name="back" size={16} />
		<span>Kembali ke rincian tagihan</span>
	</a>

	{#if loading}
		<Skeleton height="360px" radius="14px" />
	{:else if inv && methods}
		{#if activeAttempt && activeAttempt.status === 'succeeded'}
			<!-- Verified Payment Success Screen -->
			<section class="glass-panel success-card enter">
				<div class="ok-ring">
					<Icon name="check" size={36} />
				</div>
				<h1>Pembayaran berhasil</h1>
				<p class="secondary">Transaksi Anda telah diverifikasi otomatis oleh sistem.</p>

				<div class="ok-amount mono">{rupiah(activeAttempt.total_amount)}</div>

				<dl class="ok-details">
					<dt>Nomor kuitansi</dt><dd class="mono">{activeAttempt.receipt_number ?? '-'}</dd>
					<dt>Nomor tagihan</dt><dd class="mono">{inv.number}</dd>
					<dt>Metode</dt><dd>{activeAttempt.payment_method === 'qris' ? 'QRIS Dinamis' : `Virtual Account ${activeAttempt.bank_code?.toUpperCase() ?? ''}`}</dd>
					<dt>Tanggal</dt><dd>{activeAttempt.paid_at ? dateId(activeAttempt.paid_at) : '-'}</dd>
					<dt>Referensi</dt><dd class="mono">{activeAttempt.provider_reference}</dd>
				</dl>

				{#if activeAttempt.is_test}
					<div class="callout callout-warn" style="width:100%;justify-content:center">
						<Icon name="info" size={16} />
						<span>Transaksi mode sandbox (pengujian, tidak ada dana nyata yang dipotong).</span>
					</div>
				{/if}

				<div class="ok-actions">
					<a href="/portal/tagihan/{inv.id}" class="btn btn-secondary">
						<Icon name="printer" size={16} />
						<span>Lihat / cetak kuitansi</span>
					</a>
					<a href="/portal" class="btn btn-primary">Kembali ke portal</a>
				</div>
			</section>
		{:else if activeAttempt && (activeAttempt.status === 'pending_provider' || activeAttempt.status === 'creation_unknown')}
			<!-- Uncertain Provider Creation State (prevents duplicate charges on timeout) -->
			<section class="glass-panel state-card enter">
				<div class="st-ico" style="background:var(--pending-soft);color:var(--pending)">
					<Icon name="clock" size={28} />
				</div>
				<h2>Memastikan status transaksi dengan penyedia pembayaran</h2>
				<p class="secondary" style="max-width:460px">
					Koneksi ke gateway sempat terputus saat membuat transaksi
					<span class="mono">{activeAttempt.provider_reference}</span>.
					Demi keamanan, sistem menahan pembuatan kode baru agar tidak terjadi tagihan ganda.
				</p>
				<div class="ok-actions">
					<button type="button" class="btn btn-primary" onclick={checkStatus} disabled={checking}>
						<Icon name="refresh" size={16} />
						<span>{checking ? 'Memeriksa...' : 'Cek status sekarang'}</span>
					</button>
					<button type="button" class="btn btn-secondary" onclick={cancelCurrent} disabled={busy}>
						Batalkan percobaan
					</button>
				</div>
			</section>
		{:else if activeAttempt && (activeAttempt.status === 'pending' || activeAttempt.status === 'created')}
			<!-- Active Dynamic QRIS or Virtual Account Payment Screen -->
			<div class="pay-grid">
				<section class="glass-panel pay-instruction">
					<div class="pi-head">
						<div>
							<span class="pi-kicker">
								{activeAttempt.payment_method === 'qris'
									? 'QRIS Dinamis'
									: `Virtual Account ${activeAttempt.bank_code?.toUpperCase() ?? ''}`}
							</span>
							<h1 style="font-size:22px;margin-top:2px">{inv.number}</h1>
						</div>
						<div class="countdown mono" class:warn={countdown < 300}>
							<Icon name="clock" size={15} />
							<span>{formatCountdown(countdown)}</span>
						</div>
					</div>

					<div class="status-bar">
						<span class="live-dot" aria-hidden="true"></span>
						<span>{checking ? 'Memeriksa pembayaran...' : 'Menunggu pembayaran'}</span>
						<button type="button" class="btn btn-ghost btn-sm" style="margin-left:auto" onclick={checkStatus} disabled={checking}>
							<Icon name="refresh" size={14} />
							<span>Cek status</span>
						</button>
					</div>

					{#if activeAttempt.payment_method === 'qris' && activeAttempt.qr_payload}
						<div class="qr-center">
							<QrCode
								payload={activeAttempt.qr_payload}
								merchantName={activeAttempt.merchant_name ?? 'KoKos'}
								invoiceNumber={inv.number}
								amount={activeAttempt.total_amount}
								size={240}
								isTest={activeAttempt.is_test}
							/>
							<div class="qr-meta">
								<span>Merchant: <strong>{activeAttempt.merchant_name ?? 'KoKos'}</strong></span>
								<span class="mono muted">Ref: {activeAttempt.provider_reference}</span>
							</div>
						</div>
					{:else if activeAttempt.virtual_account_number}
						<div class="va-box">
							<div class="va-bank">{activeAttempt.bank_code?.toUpperCase()} Virtual Account</div>
							{#if activeAttempt.biller_code}
								<div class="va-row">
									<div>
										<span class="muted" style="font-size:12px">Kode perusahaan (biller code)</span>
										<div class="mono va-num">{activeAttempt.biller_code}</div>
									</div>
									<button type="button" class="btn btn-secondary btn-sm" onclick={() => copyText(activeAttempt?.biller_code ?? '', 'biller')}>
										<Icon name={copiedKey === 'biller' ? 'check' : 'copy'} size={14} />
										<span>{copiedKey === 'biller' ? 'Disalin' : 'Salin'}</span>
									</button>
								</div>
							{/if}
							<div class="va-row">
								<div>
									<span class="muted" style="font-size:12px">
										{activeAttempt.biller_code ? 'Kode bayar (bill key)' : 'Nomor Virtual Account'}
									</span>
									<div class="mono va-num">{activeAttempt.virtual_account_number}</div>
								</div>
								<button type="button" class="btn btn-secondary btn-sm" onclick={() => copyText(activeAttempt?.virtual_account_number ?? '', 'va')}>
									<Icon name={copiedKey === 'va' ? 'check' : 'copy'} size={14} />
									<span>{copiedKey === 'va' ? 'Disalin' : 'Salin'}</span>
								</button>
							</div>
						</div>
					{/if}

					<div class="amt-lock">
						<div>
							<span class="muted" style="font-size:12px">Nominal tepat yang harus dibayar</span>
							<div class="mono amt-big">{rupiah(activeAttempt.total_amount)}</div>
						</div>
						<button type="button" class="btn btn-ghost btn-sm" onclick={() => copyText(String(activeAttempt?.total_amount ?? 0), 'amt')}>
							<Icon name={copiedKey === 'amt' ? 'check' : 'copy'} size={14} />
							<span>{copiedKey === 'amt' ? 'Disalin' : 'Salin nominal'}</span>
						</button>
					</div>

					{#if activeAttempt.instructions.length > 0}
						<div class="steps-box">
							<h3>Cara pembayaran</h3>
							<ol>
								{#each activeAttempt.instructions as step}
									<li>{step}</li>
								{/each}
							</ol>
						</div>
					{/if}

					<div class="pi-foot">
						<button type="button" class="btn btn-ghost btn-sm" onclick={() => copyText(activeAttempt?.provider_reference ?? '', 'ref')}>
							<Icon name={copiedKey === 'ref' ? 'check' : 'copy'} size={14} />
							<span>{copiedKey === 'ref' ? 'Referensi disalin' : 'Salin referensi'}</span>
						</button>
						<button type="button" class="btn btn-danger btn-sm" onclick={cancelCurrent} disabled={busy}>
							Batalkan & ganti metode
						</button>
					</div>
				</section>

				<aside class="pay-side">
					<div class="card">
						<h3 style="margin-bottom:var(--s-3)">Ringkasan tagihan</h3>
						<dl class="sum-dl">
							<dt>Periode</dt><dd>{periodId(inv.period)}</dd>
							<dt>Kamar</dt><dd>{inv.property_name} · {inv.room_number}</dd>
							<dt>Nominal bayar</dt><dd class="mono">{rupiah(activeAttempt.amount)}</dd>
							<dt>Biaya layanan</dt><dd class="mono">{rupiah(activeAttempt.provider_fee)}</dd>
							<dt class="tot">Total</dt><dd class="mono tot">{rupiah(activeAttempt.total_amount)}</dd>
						</dl>
					</div>

					{#if activeAttempt.is_test && methods.is_sandbox_sim}
						<div class="card sandbox-box">
							<div style="font-weight:500;font-size:13px;margin-bottom:4px">Simulasi mode sandbox</div>
							<p class="muted" style="font-size:12px;margin-bottom:var(--s-3)">
								Tombol ini mengirim webhook HMAC-SHA256 ke server untuk menguji verifikasi otomatis.
							</p>
							<div class="sim-btns">
								<button type="button" class="btn btn-primary btn-sm" onclick={() => simulateSandbox('succeeded')} disabled={busy}>
									Simulasi Berhasil
								</button>
								<button type="button" class="btn btn-secondary btn-sm" onclick={() => simulateSandbox('failed')} disabled={busy}>
									Simulasi Gagal
								</button>
								<button type="button" class="btn btn-secondary btn-sm" onclick={() => simulateSandbox('expired')} disabled={busy}>
									Simulasi Kedaluwarsa
								</button>
							</div>
						</div>
					{/if}
				</aside>
			</div>
		{:else if activeAttempt && (activeAttempt.status === 'expired' || activeAttempt.status === 'failed' || activeAttempt.status === 'cancelled')}
			<section class="card state-card">
				<div class="st-ico"><Icon name={activeAttempt.status === 'expired' ? 'clock' : 'danger'} size={28} /></div>
				<h2>
					{activeAttempt.status === 'expired'
						? 'Pembayaran kedaluwarsa'
						: activeAttempt.status === 'failed'
							? 'Pembayaran gagal'
							: 'Transaksi dibatalkan'}
				</h2>
				<p class="secondary" style="max-width:420px">
					Batas waktu transaksi telah berakhir atau dibatalkan. Anda dapat membuat kode pembayaran baru tanpa risiko tagihan ganda.
				</p>
				<button type="button" class="btn btn-primary" onclick={() => (activeAttempt = null)}>
					Buat pembayaran baru
				</button>
			</section>
		{:else}
			<!-- Step 1: Payment Method Selection -->
			<div class="page-head">
				<div>
					<h1>Pilih metode pembayaran</h1>
					<p class="page-sub">{inv.number} · {periodId(inv.period)} · {inv.property_name} Kamar {inv.room_number}</p>
				</div>
				{#if methods.is_sandbox}
					<span class="sandbox-pill mono">Mode Sandbox</span>
				{/if}
			</div>

			{#if remaining <= 0}
				<div class="card state-card">
					<div class="ok-ring"><Icon name="check" size={32} /></div>
					<h2>Tagihan ini sudah lunas</h2>
					<a href="/portal/tagihan/{inv.id}" class="btn btn-primary">Lihat kuitansi</a>
				</div>
			{:else}
				<div class="pay-grid">
					<div class="method-col">
						{#if methods.enable_qris}
							<button
								type="button"
								class="method-card glass-panel"
								class:selected={selectedMethod === 'qris'}
								onclick={() => (selectedMethod = 'qris')}
							>
								<span class="mc-ico"><Icon name="grid" size={20} /></span>
								<div class="mc-body">
									<div class="mc-title">
										<span>QRIS Dinamis</span>
										<span class="mc-tag">Verifikasi otomatis</span>
									</div>
									<p class="mc-desc">Pindai dari GoPay, OVO, DANA, ShopeePay, BCA, BRI, Mandiri, atau e-wallet lainnya.</p>
								</div>
								<span class="mc-radio" aria-hidden="true"></span>
							</button>
						{/if}

						{#if methods.enable_bank_transfer}
							<div class="method-wrap glass-panel" class:selected={selectedMethod === 'bank_transfer'}>
								<button
									type="button"
									class="method-head"
									onclick={() => (selectedMethod = 'bank_transfer')}
								>
									<span class="mc-ico"><Icon name="card" size={20} /></span>
									<div class="mc-body">
										<div class="mc-title">
											<span>Transfer Bank (Virtual Account)</span>
											<span class="mc-tag">Otomatis</span>
										</div>
										<p class="mc-desc">Nomor Virtual Account unik sesuai bank pilihan Anda, tanpa perlu unggah bukti.</p>
									</div>
									<span class="mc-radio" aria-hidden="true"></span>
								</button>
								{#if selectedMethod === 'bank_transfer'}
									<div class="bank-grid">
										{#each methods.supported_banks as bank}
											<button
												type="button"
												class="bank-chip"
												class:active={selectedBank === bank.code}
												onclick={() => (selectedBank = bank.code)}
											>
												<span class="bc-code mono">{bank.code.toUpperCase()}</span>
												<span class="bc-name truncate">{bank.name}</span>
											</button>
										{/each}
									</div>
								{/if}
							</div>
						{/if}

						{#if methods.enable_manual_transfer}
							<div class="method-wrap card" class:selected={selectedMethod === 'manual'}>
								<button
									type="button"
									class="method-head"
									onclick={() => (selectedMethod = 'manual')}
								>
									<span class="mc-ico"><Icon name="banknote" size={20} /></span>
									<div class="mc-body">
										<div class="mc-title">
											<span>Transfer Manual</span>
											<span class="mc-tag neutral">Cek pengelola</span>
										</div>
										<p class="mc-desc">Transfer langsung ke rekening pemilik kos lalu unggah bukti pembayaran.</p>
									</div>
									<span class="mc-radio" aria-hidden="true"></span>
								</button>

								{#if selectedMethod === 'manual'}
									<div class="manual-body">
										{#if manualSuccess}
											<div class="callout callout-ok">
												<Icon name="check" size={16} />
												<span>Bukti transfer terkirim dan berstatus <strong>Menunggu Verifikasi</strong> oleh pengelola.</span>
											</div>
										{:else}
											<div class="bank-detail">
												<div class="bd-row">
													<span class="muted">Bank</span>
													<strong>{methods.manual_transfer.bank_name ?? 'Lihat informasi di bawah'}</strong>
												</div>
												{#if methods.manual_transfer.account_holder}
													<div class="bd-row">
														<span class="muted">Atas nama</span>
														<strong>{methods.manual_transfer.account_holder}</strong>
													</div>
												{/if}
												{#if methods.manual_transfer.account_number}
													<div class="bd-row">
														<span class="muted">Nomor rekening</span>
														<span style="display:flex;align-items:center;gap:8px">
															<strong class="mono">{methods.manual_transfer.account_number}</strong>
															<button type="button" class="btn btn-ghost btn-sm" onclick={() => copyText(methods?.manual_transfer.account_number ?? '', 'manual')}>
																<Icon name={copiedKey === 'manual' ? 'check' : 'copy'} size={14} />
															</button>
														</span>
													</div>
												{/if}
												{#if methods.manual_transfer.instructions}
													<p class="muted" style="font-size:12px;margin-top:6px">{methods.manual_transfer.instructions}</p>
												{/if}
											</div>
											<form onsubmit={submitManualProof} class="manual-form">
												<label class="file-picker">
													<Icon name="upload" size={16} />
													<span class="truncate">{manualFile ? manualFile.name : 'Pilih berkas bukti transfer (JPG/PNG/PDF)'}</span>
													<input type="file" class="sr-only" accept="image/*,application/pdf" required onchange={(e) => (manualFile = (e.currentTarget as HTMLInputElement).files?.[0] ?? null)} />
												</label>
												<button type="submit" class="btn btn-primary" disabled={!manualFile || busy}>
													{busy ? 'Mengunggah...' : 'Kirim bukti transfer'}
												</button>
											</form>
										{/if}
									</div>
								{/if}
							</div>
						{/if}
					</div>

					<aside class="pay-side">
						<div class="card">
							<h2 style="margin-bottom:var(--s-3)">Rincian pembayaran</h2>
							<div class="field" style="margin-bottom:var(--s-4)">
								<label for="pay-amt">Nominal yang dibayar (Rp)</label>
								<input
									id="pay-amt"
									type="number"
									min="1000"
									max={remaining}
									class="input mono"
									bind:value={payAmount}
								/>
								<span class="field-hint">Sisa tagihan: <span class="mono">{rupiah(remaining)}</span> (bisa bayar sebagian)</span>
							</div>

							<dl class="sum-dl">
								<dt>Nominal bayar</dt><dd class="mono">{rupiah(payAmount)}</dd>
								<dt>Biaya layanan</dt><dd class="mono">{selectedFee === 0 ? 'Gratis' : rupiah(selectedFee)}</dd>
								<dt class="tot">Total dibayar</dt><dd class="mono tot">{rupiah(grandTotal)}</dd>
							</dl>

							{#if selectedMethod !== 'manual'}
								<button
									type="button"
									class="btn btn-primary"
									style="width:100%;height:42px;margin-top:var(--s-4)"
									onclick={createOnlinePayment}
									disabled={busy || payAmount <= 0 || payAmount > remaining}
								>
									{busy
										? 'Menyiapkan transaksi...'
										: selectedMethod === 'qris'
											? 'Lanjut ke QRIS'
											: `Buat VA ${selectedBank.toUpperCase()}`}
								</button>
								<p class="muted" style="font-size:11px;margin-top:10px;text-align:center">
									Berlaku {methods.default_expiry_minutes} menit · Diverifikasi otomatis oleh server
								</p>
							{/if}
						</div>
					</aside>
				</div>
			{/if}
		{/if}
	{/if}
</div>

<style>
	.pay-wrap { max-width: 960px; margin: 0 auto; }
	.back-link { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; color: var(--text-secondary); margin-bottom: var(--s-3); }
	.sandbox-pill { font-size: 11px; font-weight: 500; padding: 4px 10px; border-radius: 6px; background: var(--pending-soft); color: var(--pending); border: 1px solid rgba(141, 90, 18, 0.25); }

	.pay-grid { display: grid; grid-template-columns: 1.55fr 1fr; gap: var(--s-5); align-items: start; }
	.method-col { display: flex; flex-direction: column; gap: var(--s-3); }
	.method-card, .method-wrap {
		width: 100%;
		border: 1px solid var(--border);
		border-radius: var(--r-lg);
		text-align: left;
		transition: border-color var(--dur-fast) var(--ease), box-shadow var(--dur-fast) var(--ease);
	}
	.method-card { display: flex; align-items: flex-start; gap: var(--s-3); padding: var(--s-4); }
	.method-head { width: 100%; display: flex; align-items: flex-start; gap: var(--s-3); padding: var(--s-4); border: 0; background: transparent; text-align: left; }
	.method-card.selected, .method-wrap.selected { border-color: var(--accent); box-shadow: 0 0 0 2px var(--accent-soft); }
	.mc-ico { width: 40px; height: 40px; border-radius: 10px; background: var(--bg-subtle); color: var(--accent-ink); display: flex; align-items: center; justify-content: center; flex-shrink: 0; }
	.mc-body { flex: 1; min-width: 0; }
	.mc-title { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: 15px; font-weight: 500; color: var(--text); }
	.mc-tag { font-size: 11px; font-weight: 500; padding: 2px 7px; border-radius: 5px; background: var(--paid-soft); color: var(--paid); }
	.mc-tag.neutral { background: var(--neutral-soft); color: var(--text-secondary); }
	.mc-desc { font-size: 13px; color: var(--text-secondary); margin-top: 4px; line-height: 1.45; }
	.mc-radio { width: 18px; height: 18px; border-radius: 999px; border: 2px solid var(--border-strong); flex-shrink: 0; margin-top: 2px; transition: border-color var(--dur-fast) var(--ease); }
	.selected .mc-radio { border-color: var(--accent); border-width: 5px; }

	.bank-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; padding: 0 var(--s-4) var(--s-4); }
	.bank-chip { display: flex; align-items: center; gap: 8px; padding: 10px 12px; border-radius: var(--r-md); border: 1px solid var(--border); background: var(--surface-raised); font-size: 13px; text-align: left; }
	.bank-chip.active { border-color: var(--accent); background: var(--accent-soft); color: var(--accent-ink); font-weight: 500; }
	.bc-code { font-size: 11px; padding: 2px 6px; border-radius: 4px; background: var(--bg-subtle); color: var(--text); }

	.manual-body { padding: 0 var(--s-4) var(--s-4); display: flex; flex-direction: column; gap: var(--s-3); }
	.bank-detail { padding: var(--s-3); background: var(--bg); border-radius: var(--r-md); border: 1px solid var(--border); display: flex; flex-direction: column; gap: 6px; font-size: 13px; }
	.bd-row { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
	.manual-form { display: flex; flex-direction: column; gap: 10px; }
	.file-picker { display: flex; align-items: center; gap: 8px; height: 38px; padding: 0 12px; border: 1px dashed var(--border-strong); border-radius: var(--r-md); background: var(--bg); color: var(--text-secondary); font-size: 13px; cursor: pointer; }
	.sr-only { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip: rect(0, 0, 0, 0); border: 0; }

	.pay-side { display: flex; flex-direction: column; gap: var(--s-4); }
	.sum-dl { display: grid; grid-template-columns: 1fr auto; gap: 10px 12px; font-size: 13px; margin: 0; }
	.sum-dl dt { color: var(--text-secondary); }
	.sum-dl dd { margin: 0; font-weight: 500; }
	.sum-dl .tot { padding-top: 10px; border-top: 1px solid var(--border); font-size: 15px; font-weight: 600; color: var(--text); }

	.pay-instruction { padding: var(--s-6); display: flex; flex-direction: column; gap: var(--s-4); }
	.pi-head { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; }
	.pi-kicker { font-size: 12px; font-weight: 500; color: var(--accent-ink); }
	.countdown { display: inline-flex; align-items: center; gap: 6px; padding: 6px 10px; border-radius: 8px; background: var(--bg-subtle); font-size: 14px; font-weight: 500; }
	.countdown.warn { background: var(--overdue-soft); color: var(--overdue); }
	.status-bar { display: flex; align-items: center; gap: 8px; padding: 8px 12px; border-radius: var(--r-md); background: var(--bg); border: 1px solid var(--border); font-size: 13px; color: var(--text-secondary); }
	.live-dot { width: 8px; height: 8px; border-radius: 999px; background: var(--pending); flex-shrink: 0; }

	.qr-center { display: flex; flex-direction: column; align-items: center; gap: var(--s-3); padding: var(--s-3) 0; }
	.qr-meta { display: flex; flex-direction: column; align-items: center; gap: 2px; font-size: 13px; }
	.va-box { padding: var(--s-4); background: var(--bg); border: 1px solid var(--border); border-radius: var(--r-md); display: flex; flex-direction: column; gap: var(--s-3); }
	.va-bank { font-size: 13px; font-weight: 500; color: var(--accent-ink); }
	.va-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
	.va-num { font-size: 22px; font-weight: 500; letter-spacing: 0.04em; color: var(--text); }

	.amt-lock { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: var(--s-3) var(--s-4); background: var(--accent-soft); border-radius: var(--r-md); }
	.amt-big { font-size: 22px; font-weight: 600; color: var(--accent-ink); }
	.steps-box h3 { font-size: 13px; margin-bottom: 8px; color: var(--text-secondary); }
	.steps-box ol { margin: 0; padding-left: 18px; display: flex; flex-direction: column; gap: 6px; font-size: 13px; color: var(--text-secondary); }
	.pi-foot { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding-top: var(--s-3); border-top: 1px solid var(--border); flex-wrap: wrap; }

	.sandbox-box { border-style: dashed; border-color: rgba(141, 90, 18, 0.35); background: var(--pending-soft); }
	.sim-btns { display: flex; flex-direction: column; gap: 6px; }

	.success-card, .state-card { display: flex; flex-direction: column; align-items: center; text-align: center; padding: var(--s-8) var(--s-6); gap: var(--s-3); max-width: 540px; margin: var(--s-4) auto; }
	.ok-ring { width: 68px; height: 68px; border-radius: 999px; background: var(--paid-soft); color: var(--paid); display: flex; align-items: center; justify-content: center; animation: pop-in 320ms var(--ease) both; }
	@keyframes pop-in { from { opacity: 0; transform: scale(0.85); } to { opacity: 1; transform: scale(1); } }
	.ok-amount { font-size: 30px; font-weight: 600; color: var(--text); margin: var(--s-1) 0; }
	.ok-details { width: 100%; display: grid; grid-template-columns: 1fr auto; gap: 8px 16px; text-align: left; padding: var(--s-4); background: var(--bg); border: 1px solid var(--border); border-radius: var(--r-md); font-size: 13px; margin: var(--s-2) 0; }
	.ok-details dt { color: var(--text-muted); }
	.ok-details dd { margin: 0; font-weight: 500; text-align: right; }
	.ok-actions { display: flex; gap: var(--s-3); flex-wrap: wrap; justify-content: center; margin-top: var(--s-2); }
	.st-ico { width: 56px; height: 56px; border-radius: 999px; background: var(--overdue-soft); color: var(--overdue); display: flex; align-items: center; justify-content: center; }

	@media (max-width: 820px) {
		.pay-grid { grid-template-columns: 1fr; }
		.bank-grid { grid-template-columns: 1fr; }
	}
</style>
