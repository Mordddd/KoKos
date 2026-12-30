<script lang="ts">
	import { onMount } from 'svelte';
	import { api, ApiError } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { theme } from '$lib/stores/theme.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { roleLabel } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';

	type TeamUser = { id: number; name: string; email: string; role: string; active: number };

	let form = $state({
		name: '',
		phone: '',
		address: '',
		invoice_prefix: 'INV',
		reminder_template: '',
		payment_info: '',
		upcoming_days: 5,
		manual_bank_name: '',
		manual_account_holder: '',
		manual_account_number: '',
		manual_instructions: ''
	});
	let gateway = $state<{
		provider: string;
		environment: string;
		configured: boolean;
		signature_key_configured?: boolean;
		single_merchant_mode?: boolean;
		enable_qris: boolean;
		enable_bank_transfer: boolean;
		enable_manual_transfer: boolean;
		default_expiry_minutes: number;
	} | null>(null);
	let users = $state<TeamUser[]>([]);
	let pwForm = $state({ current: '', new: '' });
	let busy = $state(false);
	let userModal = $state(false);
	let uForm = $state({ name: '', email: '', role: 'staff', password: '' });

	async function load() {
		const s = await api<typeof form & { gateway?: typeof gateway }>('/settings');
		form = {
			name: s.name,
			phone: s.phone ?? '',
			address: s.address ?? '',
			invoice_prefix: s.invoice_prefix,
			reminder_template: s.reminder_template,
			payment_info: s.payment_info ?? '',
			upcoming_days: s.upcoming_days,
			manual_bank_name: s.manual_bank_name ?? '',
			manual_account_holder: s.manual_account_holder ?? '',
			manual_account_number: s.manual_account_number ?? '',
			manual_instructions: s.manual_instructions ?? ''
		};
		gateway = s.gateway ?? null;
		if (auth.isOwner) {
			users = await api<TeamUser[]>('/users');
		}
	}

	onMount(load);

	async function saveSettings(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api('/settings', { method: 'PUT', body: { ...form, upcoming_days: Number(form.upcoming_days) } });
			toast.ok('Pengaturan disimpan');
			await auth.load(true);
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal menyimpan pengaturan');
		} finally {
			busy = false;
		}
	}

	async function savePassword(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api('/auth/password', { method: 'POST', body: pwForm });
			toast.ok('Kata sandi berhasil diperbarui');
			pwForm = { current: '', new: '' };
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal mengganti kata sandi');
		} finally {
			busy = false;
		}
	}

	async function addUser(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api('/users', { method: 'POST', body: uForm });
			toast.ok('Akun tim ditambahkan');
			userModal = false;
			uForm = { name: '', email: '', role: 'staff', password: '' };
			await load();
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal menambah akun');
		} finally {
			busy = false;
		}
	}

	async function toggleUserActive(u: TeamUser) {
		try {
			await api(`/users/${u.id}`, {
				method: 'PUT',
				body: { name: u.name, role: u.role, active: u.active !== 1 }
			});
			toast.ok('Status akun diperbarui');
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal mengubah status');
		}
	}

	function insertVar(v: string) {
		form.reminder_template += (form.reminder_template.endsWith(' ') ? '' : ' ') + v;
	}
</script>

<svelte:head>
	<title>Pengaturan — Kosan</title>
</svelte:head>

<div class="enter" style="max-width:860px">
	<div class="page-head">
		<div>
			<h1>Pengaturan</h1>
			<p class="page-sub">Identitas usaha kos, format tagihan, templat pengingat, tampilan, dan akun tim</p>
		</div>
	</div>

	<div class="stack">
		<section class="card">
			<h2 style="margin-bottom:var(--s-4)">Profil usaha & tagihan</h2>
			<form onsubmit={saveSettings} class="form-grid">
				<div class="field">
					<label for="s-name">Nama usaha kos</label>
					<input id="s-name" class="input" bind:value={form.name} disabled={!auth.isOwner} required />
				</div>
				<div class="field">
					<label for="s-phone">Nomor telepon pengelola</label>
					<input id="s-phone" class="input mono" bind:value={form.phone} disabled={!auth.isOwner} />
				</div>
				<div class="field form-span-2">
					<label for="s-addr">Alamat utama</label>
					<input id="s-addr" class="input" bind:value={form.address} disabled={!auth.isOwner} />
				</div>
				<div class="field">
					<label for="s-pref">Awalan nomor tagihan</label>
					<input id="s-pref" class="input mono" bind:value={form.invoice_prefix} disabled={!auth.isOwner} />
				</div>
				<div class="field">
					<label for="s-days">Hari pengingat sebelum jatuh tempo</label>
					<input id="s-days" type="number" min="1" max="30" class="input mono" bind:value={form.upcoming_days} disabled={!auth.isOwner} />
				</div>
				<div class="field form-span-2">
					<label for="s-pay">Informasi pembayaran (rekening / QRIS)</label>
					<textarea id="s-pay" class="textarea mono" rows="2" bind:value={form.payment_info} disabled={!auth.isOwner}></textarea>
				</div>
				<div class="field">
					<label for="s-mbank">Bank transfer manual</label>
					<input id="s-mbank" class="input" bind:value={form.manual_bank_name} disabled={!auth.isOwner} placeholder="Contoh: BCA" />
				</div>
				<div class="field">
					<label for="s-mnum">Nomor rekening manual</label>
					<input id="s-mnum" class="input mono" bind:value={form.manual_account_number} disabled={!auth.isOwner} placeholder="037-441-8820" />
				</div>
				<div class="field form-span-2">
					<label for="s-mholder">Nama pemilik rekening manual</label>
					<input id="s-mholder" class="input" bind:value={form.manual_account_holder} disabled={!auth.isOwner} placeholder="Hendra Wijaya" />
				</div>
				<div class="field form-span-2">
					<label for="s-minstr">Instruksi transfer manual</label>
					<textarea id="s-minstr" class="textarea" rows="2" bind:value={form.manual_instructions} disabled={!auth.isOwner} placeholder="Cantumkan nomor kamar lalu unggah bukti transfer"></textarea>
				</div>
				<div class="field form-span-2">
					<label for="s-tpl">Templat pengingat WhatsApp</label>
					<textarea id="s-tpl" class="textarea" rows="3" bind:value={form.reminder_template} disabled={!auth.isOwner}></textarea>
					<div class="chip-row">
						{#each ['[Nama]', '[Periode]', '[Nominal]', '[Tanggal]', '[Kamar]', '[Properti]'] as v}
							<button type="button" class="var-chip mono" disabled={!auth.isOwner} onclick={() => insertVar(v)}>{v}</button>
						{/each}
					</div>
				</div>
				{#if auth.isOwner}
					<div class="form-span-2" style="display:flex;justify-content:flex-end">
						<button type="submit" class="btn btn-primary" disabled={busy}>Simpan pengaturan</button>
					</div>
				{/if}
			</form>
		</section>

		{#if gateway}
			<section class="card">
				<div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px;margin-bottom:var(--s-3)">
					<div>
						<h2>Status payment gateway</h2>
						<p class="muted" style="font-size:13px">Dikonfigurasi lewat environment variable backend (kunci rahasia tidak pernah dikirim ke browser)</p>
					</div>
					<span class="mono" style="font-size:12px;padding:3px 8px;border-radius:6px;background:{gateway.environment === 'production' ? 'var(--paid-soft)' : 'var(--pending-soft)'};color:{gateway.environment === 'production' ? 'var(--paid)' : 'var(--pending)'}">
						{gateway.environment.toUpperCase()}
					</span>
				</div>
				<div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:12px;font-size:13px">
					<div><span class="muted">Provider</span><div class="mono" style="font-weight:500">{gateway.provider}</div></div>
					<div><span class="muted">Kunci signature webhook</span><div style="font-weight:500">{gateway.signature_key_configured ? 'Terpasang' : 'Belum diisi'}</div></div>
					<div><span class="muted">QRIS Dinamis</span><div style="font-weight:500">{gateway.enable_qris ? 'Aktif' : 'Nonaktif'}</div></div>
					<div><span class="muted">Virtual Account</span><div style="font-weight:500">{gateway.enable_bank_transfer ? 'Aktif' : 'Nonaktif'}</div></div>
					<div><span class="muted">Batas bayar</span><div class="mono" style="font-weight:500">{gateway.default_expiry_minutes} menit</div></div>
				</div>
			</section>
		{/if}

		<section class="card">
			<div style="display:flex;justify-content:space-between;align-items:center">
				<div>
					<h2>Tampilan</h2>
					<p class="muted" style="font-size:13px">Pilih tema warna terang atau gelap</p>
				</div>
				<div class="theme-switch">
					<button type="button" class="btn btn-sm {theme.mode === 'light' ? 'btn-primary' : 'btn-secondary'}" onclick={() => theme.set('light')}>
						<Icon name="sun" size={15} />
						<span>Terang</span>
					</button>
					<button type="button" class="btn btn-sm {theme.mode === 'dark' ? 'btn-primary' : 'btn-secondary'}" onclick={() => theme.set('dark')}>
						<Icon name="moon" size={15} />
						<span>Gelap</span>
					</button>
				</div>
			</div>
		</section>

		{#if auth.isOwner}
			<section class="card-flush">
				<div style="display:flex;justify-content:space-between;align-items:center;padding:var(--s-4) var(--s-5);border-bottom:1px solid var(--border)">
					<div>
						<h2>Akun pengelola</h2>
						<p class="muted" style="font-size:12px">Kelola akses pemilik dan staf operasional</p>
					</div>
					<button type="button" class="btn btn-secondary btn-sm" onclick={() => (userModal = true)}>
						<Icon name="plus" size={15} />
						<span>Tambah akun</span>
					</button>
				</div>
				<table class="data">
					<thead><tr><th>Nama</th><th>Email</th><th>Peran</th><th>Status</th><th class="text-right">Aksi</th></tr></thead>
					<tbody>
						{#each users as u}
							<tr>
								<td style="font-weight:500">{u.name}</td>
								<td class="mono secondary">{u.email}</td>
								<td>{roleLabel(u.role)}</td>
								<td>{u.active === 1 ? 'Aktif' : 'Nonaktif'}</td>
								<td class="text-right">
									{#if u.id !== auth.user?.id}
										<button type="button" class="btn btn-ghost btn-sm" onclick={() => toggleUserActive(u)}>
											{u.active === 1 ? 'Nonaktifkan' : 'Aktifkan'}
										</button>
									{/if}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</section>
		{/if}

		<section class="card">
			<h2 style="margin-bottom:var(--s-4)">Ganti kata sandi</h2>
			<form onsubmit={savePassword} class="form-grid">
				<div class="field">
					<label for="pw-cur">Kata sandi saat ini</label>
					<input id="pw-cur" type="password" class="input" bind:value={pwForm.current} required />
				</div>
				<div class="field">
					<label for="pw-new">Kata sandi baru</label>
					<input id="pw-new" type="password" class="input" minlength="8" bind:value={pwForm.new} placeholder="Minimal 8 karakter" required />
				</div>
				<div class="form-span-2" style="display:flex;justify-content:flex-end">
					<button type="submit" class="btn btn-secondary" disabled={busy}>Perbarui kata sandi</button>
				</div>
			</form>
		</section>
	</div>
</div>

<Modal open={userModal} title="Tambah akun pengelola" width="sm" onclose={() => (userModal = false)}>
	<form id="u-form" onsubmit={addUser} style="display:flex;flex-direction:column;gap:14px">
		<div class="field"><label for="uf-name">Nama</label><input id="uf-name" class="input" bind:value={uForm.name} required /></div>
		<div class="field"><label for="uf-email">Email</label><input id="uf-email" type="email" class="input" bind:value={uForm.email} required /></div>
		<div class="field">
			<label for="uf-role">Peran</label>
			<select id="uf-role" class="select" bind:value={uForm.role}>
				<option value="staff">Staf</option>
				<option value="owner">Pemilik</option>
			</select>
		</div>
		<div class="field"><label for="uf-pw">Kata sandi</label><input id="uf-pw" type="password" class="input" minlength="8" bind:value={uForm.password} required /></div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (userModal = false)}>Batal</button>
		<button type="submit" form="u-form" class="btn btn-primary" disabled={busy}>Simpan akun</button>
	{/snippet}
</Modal>

<style>
	.stack { display: flex; flex-direction: column; gap: var(--s-5); }
	.chip-row { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 6px; }
	.var-chip { font-size: 11px; padding: 3px 8px; border-radius: 6px; border: 1px solid var(--border); background: var(--bg); color: var(--text-secondary); }
	.var-chip:hover:not(:disabled) { background: var(--surface-hover); color: var(--text); }
	.theme-switch { display: flex; gap: 8px; }
</style>
