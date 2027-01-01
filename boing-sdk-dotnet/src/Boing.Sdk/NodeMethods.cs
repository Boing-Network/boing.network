using System;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace Boing
{
    // Complex filters follow docs/RPC-API-SPEC.md. Pass an anonymous object or JsonElement.
    // Keep raw result fields (including large decimal strings) as returned by the node.
    public partial class BoingRpcClient
    {
        private Task<JsonElement> InvokeAsync(string method, CancellationToken ct, params object?[] args)
        {
            // Omit absent trailing parameters, preserving internal null placeholders.
            int n = args.Length;
            while (n > 0 && args[n - 1] == null) n--;
            if (n != args.Length) Array.Resize(ref args, n);
            return CallAsync(method, args, ct);
        }

        // Network discovery and state
        public Task<JsonElement> HealthAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_health", ct);
        public Task<JsonElement> ChainHeightAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_chainHeight", ct);
        public Task<JsonElement> ClientVersionAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_clientVersion", ct);
        public Task<JsonElement> GetSyncStateAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getSyncState", ct);
        public Task<JsonElement> RpcSupportedMethodsAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_rpcSupportedMethods", ct);
        public Task<JsonElement> GetRpcMethodCatalogAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getRpcMethodCatalog", ct);
        public Task<JsonElement> GetRpcOpenApiAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getRpcOpenApi", ct);
        public Task<JsonElement> GetNetworkFeePolicyAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getNetworkFeePolicy", ct);
        public Task<JsonElement> GetValidatorsAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getValidators", ct);
        public Task<JsonElement> GetLeaderVrfOutputAsync(ulong? round = null, CancellationToken ct = default) =>
            InvokeAsync("boing_getLeaderVrfOutput", ct, round);
        public Task<JsonElement> GetBlockByHeightAsync(ulong height, bool includeReceipts = false, bool includeCode = false, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlockByHeight", ct, height, includeReceipts, includeCode);
        public Task<JsonElement> GetBlockByHashAsync(string hash, bool includeReceipts = false, bool includeCode = false, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlockByHash", ct, hash, includeReceipts, includeCode);
        public Task<JsonElement> GetBalanceAsync(string address, CancellationToken ct = default) =>
            InvokeAsync("boing_getBalance", ct, address);
        public Task<JsonElement> GetAccountTransactionsAsync(string address, object? page = null, CancellationToken ct = default) =>
            InvokeAsync("boing_getAccountTransactions", ct, address, page);
        public Task<JsonElement> GetAccountProofAsync(string address, CancellationToken ct = default) =>
            InvokeAsync("boing_getAccountProof", ct, address);
        public Task<JsonElement> VerifyAccountProofAsync(string proof, string stateRoot, CancellationToken ct = default) =>
            InvokeAsync("boing_verifyAccountProof", ct, proof, stateRoot);
        public Task<JsonElement> GetLogsAsync(object filter, CancellationToken ct = default) =>
            InvokeAsync("boing_getLogs", ct, filter);
        public Task<JsonElement> GetContractCodeAsync(string contract, CancellationToken ct = default) =>
            InvokeAsync("boing_getContractCode", ct, contract);
        public Task<JsonElement> SimulateContractCallAsync(string contract, string calldata, string? sender = null, object? atBlock = null, CancellationToken ct = default) =>
            InvokeAsync("boing_simulateContractCall", ct, contract, calldata, sender, atBlock);
        public Task<JsonElement> SubmitIntentAsync(string signedIntent, CancellationToken ct = default) =>
            InvokeAsync("boing_submitIntent", ct, signedIntent);
        public Task<JsonElement> RegisterDappMetricsAsync(string contract, string owner, CancellationToken ct = default) =>
            InvokeAsync("boing_registerDappMetrics", ct, contract, owner);
        public Task<JsonElement> FaucetRequestAsync(string address, CancellationToken ct = default) =>
            InvokeAsync("boing_faucetRequest", ct, address);
        public Task<JsonElement> FaucetValidatorGrantAsync(string address, CancellationToken ct = default) =>
            InvokeAsync("boing_faucetValidatorGrant", ct, address);

        // Names, assets, exchange, staking, bridge and vesting
        public Task<JsonElement> CheckNamesAsync(string[] names, CancellationToken ct = default) =>
            InvokeAsync("boing_checkNames", ct, (object)names);
        public Task<JsonElement> NamesOwnedByAsync(string address, CancellationToken ct = default) =>
            InvokeAsync("boing_namesOwnedBy", ct, address);
        public Task<JsonElement> GetNameInfoAsync(string name, CancellationToken ct = default) =>
            InvokeAsync("boing_getNameInfo", ct, name);
        public Task<JsonElement> GetTokenMetadataAsync(string id, CancellationToken ct = default) =>
            InvokeAsync("boing_getTokenMetadata", ct, new { id });
        public Task<JsonElement> GetDexTokenAsync(object query, CancellationToken ct = default) =>
            InvokeAsync("boing_getDexToken", ct, query);
        public Task<JsonElement> ListTokensAsync(object? page = null, CancellationToken ct = default) =>
            InvokeAsync("boing_listTokens", ct, page ?? new { });
        public Task<JsonElement> ListDexPoolsAsync(object? page = null, CancellationToken ct = default) =>
            InvokeAsync("boing_listDexPools", ct, page ?? new { });
        public Task<JsonElement> ListDexTokensAsync(object? page = null, CancellationToken ct = default) =>
            InvokeAsync("boing_listDexTokens", ct, page ?? new { });
        public Task<JsonElement> GetStakingRewardPoolAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getStakingRewardPool", ct);
        public Task<JsonElement> GetStakingRewardPoolSettlementAsync(ulong index, CancellationToken ct = default) =>
            InvokeAsync("boing_getStakingRewardPoolSettlement", ct, index);
        public Task<JsonElement> GetMultisigAsync(string address, object? options = null, CancellationToken ct = default) =>
            InvokeAsync("boing_getMultisig", ct, address, options);
        public Task<JsonElement> GetBridgeStatusAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getBridgeStatus", ct);
        public Task<JsonElement> GetVestingScheduleAsync(ulong scheduleId, CancellationToken ct = default) =>
            InvokeAsync("boing_getVestingSchedule", ct, scheduleId);

        // Blob storage, sampling and availability
        public Task<JsonElement> GetMediaBlobParamsAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getMediaBlobParams", ct);
        public Task<JsonElement> GetBlobAsync(string blobId, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlob", ct, blobId);
        public Task<JsonElement> GetBlobAccessAsync(string blobId, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlobAccess", ct, blobId);
        public Task<JsonElement> GetBlobMetaAsync(string blobId, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlobMeta", ct, blobId);
        public Task<JsonElement> GetBlobDasSampleAsync(string blobId, uint chunkIndex, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlobDasSample", ct, blobId, chunkIndex);
        public Task<JsonElement> GetBlobDasLightClientBatchAsync(string blobId, uint sampleCount = 8, string? vrfOutput = null, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlobDasLightClientBatch", ct, blobId, sampleCount, vrfOutput);
        public Task<JsonElement> GetBlobDasSuccinctProofPlanAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getBlobDasSuccinctProofPlan", ct);
        public Task<JsonElement> VerifyBlobDasSuccinctProofAsync(object proof, CancellationToken ct = default) =>
            InvokeAsync("boing_verifyBlobDasSuccinctProof", ct, proof);
        public Task<JsonElement> ListBlobSampleOffersAsync(string blobId, uint? chunkIndex = null, CancellationToken ct = default) =>
            InvokeAsync("boing_listBlobSampleOffers", ct, blobId, chunkIndex);
        public Task<JsonElement> ListSmtBlobSampleOffersAsync(string blobId, uint? chunkIndex = null, CancellationToken ct = default) =>
            InvokeAsync("boing_listSmtBlobSampleOffers", ct, blobId, chunkIndex);
        public Task<JsonElement> PutBlobSampleOfferAsync(object offer, CancellationToken ct = default) =>
            InvokeAsync("boing_putBlobSampleOffer", ct, offer);
        public Task<JsonElement> MatchBlobSampleOfferAsync(object match, CancellationToken ct = default) =>
            InvokeAsync("boing_matchBlobSampleOffer", ct, match);
        public Task<JsonElement> QuoteBlobSampleSettleAsync(object quote, CancellationToken ct = default) =>
            InvokeAsync("boing_quoteBlobSampleSettle", ct, quote);
        public Task<JsonElement> ListBlobSampleServeChallengesAsync(object? filter = null, CancellationToken ct = default) =>
            InvokeAsync("boing_listBlobSampleServeChallenges", ct, filter);
        public Task<JsonElement> GetBlobSampleServeChallengeAsync(object key, CancellationToken ct = default) =>
            InvokeAsync("boing_getBlobSampleServeChallenge", ct, key);

        // Quality gate, governance and validator queries
        public Task<JsonElement> QaCheckAsync(string bytecode, string? purpose = null, string? descriptionHash = null, string? assetName = null, string? assetSymbol = null, CancellationToken ct = default) =>
            InvokeAsync("boing_qaCheck", ct, bytecode, purpose, descriptionHash, assetName, assetSymbol);
        public Task<JsonElement> GetQaRegistryAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_getQaRegistry", ct);
        public Task<JsonElement> QaPoolConfigAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_qaPoolConfig", ct);
        public Task<JsonElement> QaPoolListAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_qaPoolList", ct);
        public Task<JsonElement> QaPoolVoteAsync(string txHash, string voter, string vote, string? signedVote = null, CancellationToken ct = default) =>
            InvokeAsync("boing_qaPoolVote", ct, txHash, voter, vote, signedVote);
        public Task<JsonElement> QaStatsAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_qaStats", ct);
        public Task<JsonElement> GovernanceGetProposalAsync(ulong id, CancellationToken ct = default) =>
            InvokeAsync("boing_governanceGetProposal", ct, id);
        public Task<JsonElement> GovernanceListProposalsAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_governanceListProposals", ct);
        public Task<JsonElement> ListSlashRecordsAsync(object? filter = null, CancellationToken ct = default) =>
            InvokeAsync("boing_listSlashRecords", ct, filter);
        public Task<JsonElement> ReverifySlashAppealBallotsAsync(object? filter = null, CancellationToken ct = default) =>
            InvokeAsync("boing_reverifySlashAppealBallots", ct, filter);
        public Task<JsonElement> ListBlsDualKeysAsync(CancellationToken ct = default) =>
            InvokeAsync("boing_listBlsDualKeys", ct);
        public Task<JsonElement> VerifyBlsAggregateAsync(object request, CancellationToken ct = default) =>
            InvokeAsync("boing_verifyBlsAggregate", ct, request);
        public Task<JsonElement> VerifyBlsAggregateResolveAsync(object request, CancellationToken ct = default) =>
            InvokeAsync("boing_verifyBlsAggregateResolve", ct, request);

        // Operator actions. Configure X-Boing-Operator only on a trusted server.
        public Task<JsonElement> OperatorApplyFeePolicyAsync(string configJson, CancellationToken ct = default) =>
            InvokeAsync("boing_operatorApplyFeePolicy", ct, configJson);
        public Task<JsonElement> OperatorApplyQaPolicyAsync(string registryJson, string poolConfigJson, CancellationToken ct = default) =>
            InvokeAsync("boing_operatorApplyQaPolicy", ct, registryJson, poolConfigJson);
        public Task<JsonElement> GovernanceProposeAsync(string key, string valueJson, CancellationToken ct = default) =>
            InvokeAsync("boing_governancePropose", ct, key, valueJson);
        public Task<JsonElement> GovernanceVoteAsync(ulong id, string voter, bool approve, string? weight = null, CancellationToken ct = default) =>
            InvokeAsync("boing_governanceVote", ct, id, voter, approve, weight);
        public Task<JsonElement> GovernanceAdvanceCoolingAsync(ulong id, CancellationToken ct = default) =>
            InvokeAsync("boing_governanceAdvanceCooling", ct, id);
        public Task<JsonElement> GovernanceAdvanceExecutionAsync(ulong id, CancellationToken ct = default) =>
            InvokeAsync("boing_governanceAdvanceExecution", ct, id);
        public Task<JsonElement> GovernanceExecuteAsync(ulong id, CancellationToken ct = default) =>
            InvokeAsync("boing_governanceExecute", ct, id);
        public Task<JsonElement> RegisterBlsDualKeyAsync(string accountId, string publicKey, string proof, ulong? chainId = null, CancellationToken ct = default) =>
            InvokeAsync("boing_registerBlsDualKey", ct, accountId, publicKey, proof, chainId);
        public Task<JsonElement> SubmitSlashAppealAsync(ulong slashId, string evidence, CancellationToken ct = default) =>
            InvokeAsync("boing_submitSlashAppeal", ct, slashId, evidence);
        public Task<JsonElement> ResolveSlashAppealAsync(ulong appealId, bool approved, CancellationToken ct = default) =>
            InvokeAsync("boing_resolveSlashAppeal", ct, appealId, approved);
    }
}
