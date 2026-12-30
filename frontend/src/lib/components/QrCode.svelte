<script lang="ts">
	import QRCode from 'qrcode';
	import { rupiah } from '$lib/format';
	import Icon from './Icon.svelte';

	type Props = {
		payload: string;
		merchantName?: string;
		invoiceNumber?: string;
		amount?: number;
		size?: number;
		isTest?: boolean;
	};

	let {
		payload,
		merchantName = 'KoKos',
		invoiceNumber = '',
		amount = 0,
		size = 240,
		isTest = false
	}: Props = $props();

	let canvasEl = $state<HTMLCanvasElement | null>(null);
	let err = $state('');

	$effect(() => {
		if (!canvasEl || !payload) return;
		err = '';
		QRCode.toCanvas(
			canvasEl,
			payload,
			{
				width: size,
				margin: 2,
				errorCorrectionLevel: 'M',
				color: { dark: '#252923', light: '#FFFFFF' }
			},
			(e) => {
				if (e) err = 'Gagal merender kode QR';
			}
		);
	});

	async function downloadPng() {
		if (!payload) return;
		const qrDataUrl = await QRCode.toDataURL(payload, {
			width: 480,
			margin: 2,
			errorCorrectionLevel: 'M',
			color: { dark: '#252923', light: '#FFFFFF' }
		});
		const img = new Image();
		img.src = qrDataUrl;
		await new Promise((res) => (img.onload = res));

		const c = document.createElement('canvas');
		c.width = 600;
		c.height = 740;
		const ctx = c.getContext('2d');
		if (!ctx) return;

		ctx.fillStyle = '#FFFFFF';
		ctx.fillRect(0, 0, c.width, c.height);

		ctx.fillStyle = '#252923';
		ctx.font = '600 22px system-ui, -apple-system, sans-serif';
		ctx.textAlign = 'center';
		ctx.fillText(isTest ? `${merchantName} (SANDBOX)` : merchantName, 300, 56);

		ctx.fillStyle = '#585E56';
		ctx.font = '500 16px system-ui, -apple-system, sans-serif';
		if (invoiceNumber) ctx.fillText(invoiceNumber, 300, 84);

		ctx.drawImage(img, 60, 108, 480, 480);

		ctx.fillStyle = '#727870';
		ctx.font = '500 15px system-ui, -apple-system, sans-serif';
		ctx.fillText('Total Pembayaran', 300, 626);

		ctx.fillStyle = '#252923';
		ctx.font = '600 32px monospace';
		ctx.fillText(rupiah(amount), 300, 668);

		ctx.fillStyle = '#727870';
		ctx.font = '400 13px system-ui, -apple-system, sans-serif';
		ctx.fillText('QRIS Dinamis · KoKos', 300, 708);

		const link = document.createElement('a');
		link.download = `QRIS-${invoiceNumber || 'tagihan'}.png`;
		link.href = c.toDataURL('image/png');
		link.click();
	}
</script>

<div class="qr-box">
	{#if err}
		<div class="qr-err">{err}</div>
	{:else}
		<div class="qr-frame">
			{#if isTest}
				<span class="qr-badge mono">SANDBOX TEST</span>
			{/if}
			<canvas bind:this={canvasEl} width={size} height={size}></canvas>
		</div>
		<button type="button" class="btn btn-secondary btn-sm" onclick={downloadPng}>
			<Icon name="download" size={15} />
			<span>Unduh QR PNG</span>
		</button>
	{/if}
</div>

<style>
	.qr-box {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--s-3);
	}
	.qr-frame {
		position: relative;
		padding: 12px;
		background: #ffffff;
		border: 1px solid var(--border);
		border-radius: var(--r-lg);
		box-shadow: var(--shadow-sm);
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.qr-frame canvas {
		display: block;
		max-width: 100%;
		height: auto;
	}
	.qr-badge {
		position: absolute;
		top: 8px;
		right: 8px;
		font-size: 10px;
		font-weight: 500;
		padding: 2px 6px;
		border-radius: 4px;
		background: var(--pending-soft);
		color: var(--pending);
		border: 1px solid rgba(141, 90, 18, 0.25);
	}
	.qr-err {
		padding: var(--s-6);
		color: var(--overdue);
		font-size: 13px;
	}
</style>
