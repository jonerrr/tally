import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig(({ command }) => ({
  server: {
    proxy: {
      '/api': 'http://127.0.0.1:8080'
    }
  },
  plugins: [
    sveltekit({
      adapter: adapter(),
      paths: { relative: false },
      csp: command === 'build' ? {
        mode: 'hash',
        directives: {
          'default-src': ['none'],
          'script-src': ['self'],
          'style-src': ['self'],
          // SvelteKit applies this inline style to its accessibility announcer.
          'style-src-attr': ['unsafe-hashes', 'sha256-S8qMpvofolR8Mpjy4kQvEm7m1q8clzU4dfDH0AmvZjo='],
          'img-src': ['self'],
          'connect-src': ['self'],
          'base-uri': ['none'],
          'form-action': ['self']
        }
      } : undefined
    })
  ]
}));
