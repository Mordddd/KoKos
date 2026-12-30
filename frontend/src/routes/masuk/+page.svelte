<script lang="ts">
	import { goto } from '$app/navigation';
	import { auth } from '$lib/stores/auth.svelte';
	import { ApiError } from '$lib/api';
	import Icon from '$lib/components/Icon.svelte';

	let email = $state('');
	let password = $state('');
	let showPw = $state(false);
	let busy = $state(false);
	let errorMsg = $state('');
	let fields = $state<Record<string, string>>({});

	async function submit(e: SubmitEvent) {
		e.preventDefault();
		errorMsg = '';
		fields = {};
		busy = true;
		try {
			const user = await auth.login(email, password);
			goto(user.role === 'tenant' ? '/portal' : '/');
		} catch (err) {
			if (err instanceof ApiError) {
				errorMsg = err.message;
				fields = err.fields;
			} else {
				errorMsg = 'Tidak dapat terhubung ke server';
			}
		} finally {
			busy = false;
		}
	}

	function fillDemo(e: string) {
		email = e;
		password = 'kosan1234';
		errorMsg = '';
		fields = {};
	}
</script>

<svelte:head>
	<title>Masuk — Kosan</title>
</svelte:head>

<div class="login-page">
	<div class="login-side">
		<div class="login-brand">
			<span class="brand-mark" aria-hidden="true">
				<svg width="18" height="18" viewBox="0 0 24 24" fill="none">
					<rect x="4" y="4" width="7" height="7" rx="1.5" fill="currentColor" />
					<rect x="13" y="4" width="7" height="7" rx="1.5" fill="currentColor" opacity="0.45" />
					<rect x="4" y="13" width="7" height="7" rx="1.5" fill="currentColor" opacity="0.45" />
					<rect x="13" y="13" width="7" height="7" rx="1.5" fill="currentColor" />
				</svg>
			</span>
			<span>Kosan</span>
		</div>

		<div class="side-copy">
			<h1>Tagihan kos bulanan, rapi tanpa hitung ulang</h1>
			<p>
				Kelola kamar, penyewa, angka meteran listrik, kuitansi pembayaran, dan laporan bulanan dari
				satu buku catatan digital.
			</p>
		</div>

		<!-- Calm product moment: miniature room & billing ledger preview -->
		<div class="preview-card glass-panel" aria-hidden="true">
			<div class="pv-head">
				<span>Kos Cendana Putra</span>
				<span class="mono muted">10 kamar</span>
			</div>
			<div class="pv-rows">
				<div class="pv-row">
					<span class="pv-code mono">A1</span>
					<span class="pv-name">Budi Santoso</span>
					<span class="pv-amt mono">Rp1.635.000</span>
					<span class="pv-dot dot-pending"></span>
				</div>
				<div class="pv-row">
					<span class="pv-code mono">A2</span>
					<span class="pv-name">Dimas Pratama</span>
					<span class="pv-amt mono">Rp1.620.000</span>
					<span class="pv-dot dot-paid"></span>
				</div>
				<div class="pv-row">
					<span class="pv-code mono">B1</span>
					<span class="pv-name">Bagas Saputra</span>
					<span class="pv-amt mono">Rp1.785.000</span>
					<span class="pv-dot dot-paid"></span>
				</div>
				<div class="pv-row">
					<span class="pv-code mono">A4</span>
					<span class="pv-name muted">Tersedia</span>
					<span class="pv-amt mono muted">Rp1.200.000</span>
					<span class="pv-dot dot-free"></span>
				</div>
			</div>
		</div>

		<p class="side-foot muted">Zona waktu Asia/Jakarta · Format Rupiah</p>
	</div>

	<div class="login-main">
		<div class="login-card card enter">
			<div class="form-head">
				<h2>Masuk ke akun</h2>
				<p class="secondary">Gunakan email pengelola atau akun portal penyewa</p>
			</div>

			{#if errorMsg}
				<div class="callout callout-error" role="alert">
					<Icon name="danger" size={16} />
					<span>{errorMsg}</span>
				</div>
			{/if}

			<form onsubmit={submit} class="login-form">
				<div class="field">
					<label for="email">Email</label>
					<input
						id="email"
						type="email"
						class="input"
						autocomplete="username"
						bind:value={email}
						placeholder="nama@domain.id"
						aria-invalid={fields.email ? 'true' : undefined}
						required
					/>
					{#if fields.email}
						<span class="field-error">{fields.email}</span>
					{/if}
				</div>

				<div class="field">
					<label for="password">Kata sandi</label>
					<div class="pw-wrap">
						<input
							id="password"
							type={showPw ? 'text' : 'password'}
							class="input"
							autocomplete="current-password"
							bind:value={password}
							placeholder="Minimal 8 karakter"
							aria-invalid={fields.password ? 'true' : undefined}
							required
						/>
						<button
							type="button"
							class="pw-toggle"
							onclick={() => (showPw = !showPw)}
							aria-label={showPw ? 'Sembunyikan kata sandi' : 'Tampilkan kata sandi'}
						>
							<Icon name={showPw ? 'eyeOff' : 'eye'} size={16} />
						</button>
					</div>
					{#if fields.password}
						<span class="field-error">{fields.password}</span>
					{/if}
				</div>

				<button type="submit" class="btn btn-primary submit-btn" disabled={busy}>
					{busy ? 'Memeriksa...' : 'Masuk'}
				</button>
			</form>

			<div class="demo-box">
				<div class="demo-title">Akun contoh lokal</div>
				<div class="demo-grid">
					<button type="button" class="demo-chip" onclick={() => fillDemo('pemilik@koscendana.id')}>
						<span>Pemilik</span>
						<span class="mono muted">pemilik@koscendana.id</span>
					</button>
					<button type="button" class="demo-chip" onclick={() => fillDemo('staf@koscendana.id')}>
						<span>Staf</span>
						<span class="mono muted">staf@koscendana.id</span>
					</button>
					<button type="button" class="demo-chip" onclick={() => fillDemo('budi@penyewa.id')}>
						<span>Penyewa</span>
						<span class="mono muted">budi@penyewa.id</span>
					</button>
				</div>
				<p class="demo-note muted">Kata sandi semua akun contoh: <code class="mono">kosan1234</code></p>
			</div>
		</div>
	</div>
</div>

<style>
	.login-page {
		min-height: 100vh;
		display: grid;
		grid-template-columns: 1.05fr 1fr;
		background: var(--bg);
	}
	.login-side {
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		padding: var(--s-8) var(--s-10);
		background: var(--bg-subtle);
		border-right: 1px solid var(--border);
		gap: var(--s-6);
	}
	.login-brand {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		font-size: 17px;
		font-weight: 600;
	}
	.brand-mark {
		width: 34px;
		height: 34px;
		border-radius: 9px;
		background: var(--accent);
		color: var(--accent-text);
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.side-copy {
		max-width: 440px;
	}
	.side-copy h1 {
		font-size: 34px;
		line-height: 1.15;
		font-weight: 500;
		letter-spacing: -0.02em;
		color: var(--text);
	}
	.side-copy p {
		margin-top: var(--s-4);
		color: var(--text-secondary);
		font-size: 15px;
		line-height: 1.6;
	}
	.preview-card {
		max-width: 440px;
		padding: var(--s-4);
	}
	.pv-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		font-size: 13px;
		font-weight: 500;
		padding-bottom: var(--s-3);
		border-bottom: 1px solid var(--border);
	}
	.pv-rows {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin-top: var(--s-2);
	}
	.pv-row {
		display: grid;
		grid-template-columns: 38px 1fr auto 8px;
		align-items: center;
		gap: var(--s-3);
		height: 36px;
		font-size: 13px;
	}
	.pv-code {
		font-size: 12px;
		background: var(--bg-subtle);
		border: 1px solid var(--border);
		border-radius: 5px;
		text-align: center;
		padding: 2px 0;
	}
	.pv-dot {
		width: 7px;
		height: 7px;
		border-radius: 999px;
	}
	.dot-paid {
		background: var(--paid);
	}
	.dot-pending {
		background: var(--pending);
	}
	.dot-free {
		background: var(--accent);
		opacity: 0.6;
	}
	.side-foot {
		font-size: 12px;
	}

	.login-main {
		display: flex;
		align-items: center;
		justify-content: center;
		padding: var(--s-6);
	}
	.login-card {
		width: 100%;
		max-width: 420px;
		padding: var(--s-8);
		display: flex;
		flex-direction: column;
		gap: var(--s-5);
	}
	.form-head h2 {
		font-size: 22px;
		font-weight: 500;
	}
	.form-head p {
		font-size: 13px;
		margin-top: 4px;
	}
	.login-form {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.pw-wrap {
		position: relative;
	}
	.pw-wrap .input {
		padding-right: 40px;
	}
	.pw-toggle {
		position: absolute;
		right: 6px;
		top: 50%;
		transform: translateY(-50%);
		width: 30px;
		height: 30px;
		border: 0;
		background: transparent;
		color: var(--text-muted);
		display: flex;
		align-items: center;
		justify-content: center;
		border-radius: 6px;
	}
	.pw-toggle:hover {
		background: var(--surface-hover);
		color: var(--text);
	}
	.submit-btn {
		height: 40px;
		margin-top: var(--s-1);
	}

	.demo-box {
		padding-top: var(--s-4);
		border-top: 1px solid var(--border);
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.demo-title {
		font-size: 12px;
		font-weight: 500;
		color: var(--text-muted);
	}
	.demo-grid {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.demo-chip {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-2);
		height: 34px;
		padding: 0 var(--s-3);
		border: 1px solid var(--border);
		border-radius: var(--r-md);
		background: var(--bg);
		font-size: 13px;
		transition: background-color var(--dur-fast) var(--ease), border-color var(--dur-fast) var(--ease);
	}
	.demo-chip:hover {
		background: var(--surface-hover);
		border-color: var(--border-strong);
	}
	.demo-note {
		font-size: 12px;
		margin-top: 2px;
	}

	@media (max-width: 900px) {
		.login-page {
			grid-template-columns: 1fr;
		}
		.login-side {
			display: none;
		}
		.login-card {
			padding: var(--s-6);
		}
	}
</style>
