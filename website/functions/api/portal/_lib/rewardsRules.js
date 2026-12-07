/** Quest Rewards rules (website/src/config/rewards-rules-v1.json), shared by the API, the indexer and the payout script. */
import rules from '../../../../src/config/rewards-rules-v1.json' with { type: 'json' };

export const REWARDS_RULES = rules;
