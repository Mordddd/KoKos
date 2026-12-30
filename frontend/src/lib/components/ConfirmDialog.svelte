<script lang="ts">
	import Modal from './Modal.svelte';

	type Props = {
		open: boolean;
		title: string;
		message: string;
		confirmLabel?: string;
		danger?: boolean;
		busy?: boolean;
		requireReason?: boolean;
		reasonLabel?: string;
		onconfirm: (reason: string) => void;
		onclose: () => void;
	};

	let {
		open,
		title,
		message,
		confirmLabel = 'Konfirmasi',
		danger = false,
		busy = false,
		requireReason = false,
		reasonLabel = 'Alasan',
		onconfirm,
		onclose
	}: Props = $props();

	let reason = $state('');
	let err = $state('');

	$effect(() => {
		if (open) {
			reason = '';
			err = '';
		}
	});

	function submit() {
		if (requireReason && !reason.trim()) {
			err = `${reasonLabel} wajib diisi`;
			return;
		}
		onconfirm(reason.trim());
	}
</script>

<Modal {open} {title} width="sm" {onclose}>
	<p class="confirm-msg">{message}</p>
	{#if requireReason}
		<div class="field" style="margin-top: var(--s-4)">
			<label for="confirm-reason">{reasonLabel}</label>
			<textarea
				id="confirm-reason"
				class="textarea"
				rows="2"
				bind:value={reason}
				placeholder="Tuliskan alasan singkat"
				aria-invalid={err ? 'true' : undefined}
			></textarea>
			{#if err}
				<span class="field-error">{err}</span>
			{/if}
		</div>
	{/if}
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={onclose} disabled={busy}>Batal</button>
		<button
			type="button"
			class="btn {danger ? 'btn-danger' : 'btn-primary'}"
			onclick={submit}
			disabled={busy}
		>
			{busy ? 'Memproses...' : confirmLabel}
		</button>
	{/snippet}
</Modal>

<style>
	.confirm-msg {
		color: var(--text-secondary);
		line-height: 1.55;
	}
</style>
