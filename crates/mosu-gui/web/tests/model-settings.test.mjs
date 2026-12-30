import assert from 'node:assert/strict';
import test from 'node:test';
import { bindModel, modelDraft, serializeModels } from '../src/lib/models.ts';

const service = (id) => ({
  id,
  name: id,
  base_url: 'https://' + id + '.invalid/v1',
  api_key: 'fake-' + id,
  protocol: 'open_ai_chat',
  enabled: true,
  // Rust skips empty lists when serializing provider profiles.
});

test('legacy dedicated writer can share only the URL with the primary model', () => {
  const input = {
    ...service('a'),
    model: 'collector',
    write_model: 'editor',
    write_api_key: 'independent',
  };
  const result = serializeModels(modelDraft(input));
  assert.equal(result.write_base_url, input.base_url);
  assert.equal(result.write_api_key, 'independent');
  assert.equal(result.api_key, 'fake-a');
  const writer = result.providers.find((p) => p.id === result.role_providers.write_model);
  assert.equal(writer.api_key, result.write_api_key);
  assert.deepEqual(serializeModels(modelDraft(result)), result);
});

test('never attach the primary credential to a standalone writer on a different host', () => {
  const result = serializeModels(
    modelDraft({
      ...service('a'),
      model: 'collector',
      write_model: 'other',
      write_base_url: service('b').base_url,
    })
  );
  assert.equal(result.write_api_key, '');
});

test('switching between services with the same model ID preserves all hand-entered roles', () => {
  const roles = ['write_model', 'reply_model', 'bot_model', 'clone_model', 'analytics_model'];
  const config = {
    providers: [service('a'), service('b')],
    model: 'shared',
    active_provider_id: 'a',
    ...Object.fromEntries(roles.map((f) => [f, 'manual-' + f])),
  };
  const switched = serializeModels(bindModel(modelDraft(config), 'model', 'b', 'shared'));
  for (const field of roles) {
    assert.equal(switched.role_providers[field], 'a');
    assert.equal(switched[field], config[field]);
  }
  assert.equal(switched.write_api_key, 'fake-a');
  assert.equal(switched.api_key, 'fake-b');
  assert.equal(switched.active_provider_id, 'b');
  assert.deepEqual(switched.detected_models, []);
});

test('leaving a role blank means follow the upstream role through a change of service', () => {
  const raw = {
    providers: [service('a'), service('b')],
    active_provider_id: 'a',
    model: 'old',
    write_model: 'writer',
    role_providers: { write_model: 'a' },
  };
  const follow = bindModel(modelDraft(raw), 'write_model', '', '');
  const saved = serializeModels(bindModel(follow, 'model', 'b', 'new'));
  assert.deepEqual(saved.role_providers, { model: 'b' });
  assert.equal(saved.write_api_key, null);
  assert.equal(saved.write_model, null);
  assert.equal(saved.write_base_url, null);
});
